// app/src-tauri/src/build/target.rs — Build de la vraie cible pour la jauge
// mémoire (section 14, étape 11 ; limite E3, section 13).
//
// - Seul un projet STM32CubeMX brut a une vraie cible : il est compilé avec sa
//   propre chaîne (cmake/gcc-arm-none-eabi.cmake de CubeMX), dans un dossier
//   du cache distinct de celui du build « sim ». Le projet n'est pas modifié.
// - L'occupation vient de l'éditeur de liens (-Wl,--print-memory-usage) :
//   régions du .ld, tas et pile réservés compris, comme le Build Analyzer de
//   STM32CubeIDE. Le relevé est gardé dans le dossier de build : un build
//   sans nouvelle édition de liens rend le relevé précédent.
// - Le build tourne en arrière-plan, à priorité basse ; abandonner sa tâche
//   tue tout l'arbre de processus (platform::BackgroundGuard).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::platform;
use crate::platform::paths::cmake_path;

/// Fichier de chaîne généré par CubeMX.
const CUBEMX_TOOLCHAIN_FILE: [&str; 2] = ["cmake", "gcc-arm-none-eabi.cmake"];

/// Relevé de l'éditeur de liens gardé dans le dossier de build.
const MEMORY_REPORT_FILE: &str = "prebench-memory-usage.txt";

/// En-tête du relevé de --print-memory-usage (GNU ld).
const REPORT_HEADER: &str = "Memory region";

/// Fin de sortie gardée par flux (stdout, stderr) : tampon borné (règle 16.2.11).
const LOG_TAIL_BYTES: usize = 256 * 1024;

/// Occupation d'une famille de régions, en octets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Region {
    pub used: u64,
    pub size: u64,
}

/// Occupation RAM et flash donnée par l'éditeur de liens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MemoryUsage {
    pub ram: Region,
    pub flash: Region,
}

/// Ce que permet le projet ouvert.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// Pas de vraie cible (projet non CubeMX) : jauge « indisponible ».
    Unavailable(&'static str),
    /// Projet CubeMX, mais arm-none-eabi-gcc introuvable.
    ToolchainMissing,
    Ready {
        toolchain_file: PathBuf,
        /// PATH donné à CMake : dossier de la chaîne ARM en tête.
        search_path: OsString,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum TargetError {
    #[error("{0}")]
    Tool(String),
    #[error("build de la vraie cible en échec :\n{log}")]
    Failed {
        log: String,
        /// Indication de réparation (chaîne ARM sans newlib…).
        hint: Option<String>,
    },
    #[error("l'éditeur de liens n'a pas donné l'occupation mémoire (--print-memory-usage)")]
    NoReport,
    #[error("erreur d'entrée/sortie : {0}")]
    Io(#[from] std::io::Error),
}

/// Fichier de chaîne CubeMX du projet, s'il en a un et qu'il est brut.
pub fn cubemx_toolchain_file(project: &Path) -> Option<PathBuf> {
    let file = CUBEMX_TOOLCHAIN_FILE
        .iter()
        .fold(project.to_path_buf(), |p, s| p.join(s));
    (super::is_raw_cubemx(project) && project.join("CMakeLists.txt").is_file() && file.is_file())
        .then_some(file)
}

/// Décide si la jauge peut être calculée. `search_path` : PATH complété de
/// la détection des outils du build « sim ».
pub fn plan(project: &Path, search_path: &OsStr) -> Plan {
    let Some(toolchain_file) = cubemx_toolchain_file(project) else {
        return Plan::Unavailable("projet non CubeMX : pas de vraie cible à compiler");
    };
    let Some(arm_dir) = platform::toolchain::find_arm_toolchain(search_path) else {
        return Plan::ToolchainMissing;
    };
    let dirs = std::iter::once(arm_dir).chain(std::env::split_paths(search_path));
    match std::env::join_paths(dirs) {
        Ok(search_path) => Plan::Ready {
            toolchain_file,
            search_path,
        },
        Err(_) => Plan::ToolchainMissing,
    }
}

/// Dossier de build de la vraie cible : à côté de celui du build « sim ».
pub fn target_dir_for(cache_dir: &Path, project: &Path) -> PathBuf {
    let sim = super::build_dir_for(cache_dir, project);
    let name = sim
        .file_name()
        .map(|n| format!("{}-arm", n.to_string_lossy()))
        .unwrap_or_else(|| "arm".into());
    sim.with_file_name(name)
}

/// Configure (si besoin) et compile la vraie cible, puis lit l'occupation.
pub async fn build(
    cmake: &Path,
    project: &Path,
    target_dir: &Path,
    toolchain_file: &Path,
    search_path: &OsStr,
) -> Result<MemoryUsage, TargetError> {
    let mut log = String::new();
    if !target_dir.join("CMakeCache.txt").is_file() {
        std::fs::create_dir_all(target_dir)?;
        let mut args = vec![
            "-S".to_string(),
            cmake_path(project),
            "-B".into(),
            cmake_path(target_dir),
            format!("-DCMAKE_TOOLCHAIN_FILE={}", cmake_path(toolchain_file)),
            // Configuration par défaut de CubeMX et de STM32CubeIDE.
            "-DCMAKE_BUILD_TYPE=Debug".into(),
            // Le fichier de chaîne fixe CMAKE_EXE_LINKER_FLAGS ; la variante
            // propre à Debug reste libre et s'y ajoute.
            "-DCMAKE_EXE_LINKER_FLAGS_DEBUG=-Wl,--print-memory-usage".into(),
        ];
        args.extend(platform::cmake_generator_args());
        if let Err(e) = run_background(cmake, &args, search_path, &mut log).await {
            // Ignoré : un cache CMake incomplet serait pire qu'aucun.
            let _ = std::fs::remove_dir_all(target_dir);
            return Err(e);
        }
    }
    let args = vec![
        "--build".to_string(),
        cmake_path(target_dir),
        "--parallel".into(),
    ];
    run_background(cmake, &args, search_path, &mut log).await?;

    let report_path = target_dir.join(MEMORY_REPORT_FILE);
    match memory_report(&log) {
        Some(report) => {
            std::fs::write(&report_path, report)?;
            parse_memory_usage(report).ok_or(TargetError::NoReport)
        }
        // Rien à relier : le relevé de la dernière édition de liens vaut encore.
        None => std::fs::read_to_string(&report_path)
            .ok()
            .and_then(|r| parse_memory_usage(&r))
            .ok_or(TargetError::NoReport),
    }
}

/// Lance un outil à priorité basse ; sa sortie (fin bornée) va dans `log`.
async fn run_background(
    program: &Path,
    args: &[String],
    search_path: &OsStr,
    log: &mut String,
) -> Result<(), TargetError> {
    let mut cmd = platform::background_tool_command(program);
    cmd.args(args)
        .env("PATH", search_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| {
        TargetError::Tool(format!("{} impossible à lancer : {e}", program.display()))
    })?;
    // Déclaré après `child` : détruit avant lui si la tâche est abandonnée.
    let mut guard = platform::after_background_spawn(&child);
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (status, out, err) = tokio::join!(child.wait(), read_tail(out), read_tail(err));
    guard.disarm();
    log.push_str(&String::from_utf8_lossy(&out));
    log.push_str(&String::from_utf8_lossy(&err));
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(_) => Err(TargetError::Failed {
            hint: repair_hint(log),
            log: log.clone(),
        }),
        Err(e) => Err(TargetError::Tool(format!("{} : {e}", program.display()))),
    }
}

/// Lit un flux jusqu'au bout et n'en garde que la fin.
async fn read_tail(stream: Option<impl AsyncRead + Unpin>) -> Vec<u8> {
    let Some(mut stream) = stream else {
        return Vec::new();
    };
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > 2 * LOG_TAIL_BYTES {
                    buf.drain(..buf.len() - LOG_TAIL_BYTES);
                }
            }
        }
    }
    if buf.len() > LOG_TAIL_BYTES {
        buf.drain(..buf.len() - LOG_TAIL_BYTES);
    }
    buf
}

/// Chaîne sans bibliothèque C (formule Homebrew arm-none-eabi-gcc) : l'édition
/// de liens d'un projet CubeMX échoue sur nano.specs ou -lc.
fn repair_hint(log: &str) -> Option<String> {
    let no_libc = log.contains("nano.specs")
        && (log.contains("No such file") || log.contains("cannot read spec"))
        || log.contains("cannot find -lc");
    no_libc.then(|| {
        format!(
            "chaîne ARM sans newlib (bibliothèque C) : installez la chaîne officielle ({}, {}) : {}",
            "gcc-arm-embedded / Arm GNU Toolchain",
            platform::ARM_TOOLCHAIN_SIZE,
            platform::ARM_TOOLCHAIN_INSTALL
        )
    })
}

/// Dernier relevé --print-memory-usage de la sortie, en-tête compris.
fn memory_report(log: &str) -> Option<&str> {
    log.rfind(REPORT_HEADER).map(|start| &log[start..])
}

/// Additionne les régions du relevé : FLASH / ROM d'un côté, toute région
/// dont le nom contient RAM de l'autre (RAM, CCMRAM, RAM_D1…). Les autres
/// (SRAM de sauvegarde BKPSRAM, OTP…) sont ignorées. `None` si l'une des deux manque.
pub fn parse_memory_usage(report: &str) -> Option<MemoryUsage> {
    let mut ram = Region::default();
    let mut flash = Region::default();
    let (mut has_ram, mut has_flash) = (false, false);
    for line in report
        .lines()
        .skip_while(|l| !l.contains(REPORT_HEADER))
        .skip(1)
    {
        let mut words = line.split_whitespace();
        let (Some(name), Some(used), Some(used_unit), Some(size), Some(size_unit)) = (
            words.next(),
            words.next(),
            words.next(),
            words.next(),
            words.next(),
        ) else {
            break;
        };
        let Some(name) = name.strip_suffix(':') else {
            break;
        };
        let (Some(used), Some(size)) = (bytes(used, used_unit), bytes(size, size_unit)) else {
            break;
        };
        let name = name.to_ascii_uppercase();
        let region = if name.contains("BKP") {
            continue; // SRAM de sauvegarde : hors de ram_kb
        } else if name.contains("FLASH") || name.contains("ROM") {
            has_flash = true;
            &mut flash
        } else if name.contains("RAM") {
            has_ram = true;
            &mut ram
        } else {
            continue;
        };
        region.used = region.used.saturating_add(used);
        region.size = region.size.saturating_add(size);
    }
    (has_ram && has_flash).then_some(MemoryUsage { ram, flash })
}

/// Valeur de GNU ld (« 2152 B », « 96 KB » : multiples de 1024).
fn bytes(value: &str, unit: &str) -> Option<u64> {
    let value: u64 = value.parse().ok()?;
    let factor: u64 = match unit {
        "B" => 1,
        "KB" => 1 << 10,
        "MB" => 1 << 20,
        "GB" => 1 << 30,
        _ => return None,
    };
    value.checked_mul(factor)
}

/// Écart entre les régions du .ld et la carte (ram_kb, flash_kb) ; `None`
/// s'ils concordent.
pub fn board_mismatch(usage: &MemoryUsage, ram_kb: u32, flash_kb: u32) -> Option<String> {
    let ram = u64::from(ram_kb) * 1024;
    let flash = u64::from(flash_kb) * 1024;
    if usage.ram.size == ram && usage.flash.size == flash {
        return None;
    }
    Some(format!(
        "régions du script d'édition de liens (RAM {} Ko, flash {} Ko) différentes de la carte (RAM {ram_kb} Ko, flash {flash_kb} Ko) : la jauge est rapportée à la carte",
        usage.ram.size / 1024,
        usage.flash.size / 1024
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sortie réelle de arm-none-eabi-gcc 15.3 sur tests/cubemx-nucleo-f401re.
    const REPORT: &str = "[100%] Linking C executable cubemx-nucleo-f401re.elf
Memory region         Used Size  Region Size  %age Used
             RAM:        2152 B        96 KB      2.19%
           FLASH:       19004 B       512 KB      3.62%
[100%] Built target cubemx-nucleo-f401re
";

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
    }

    #[test]
    fn parses_linker_report() {
        let usage = parse_memory_usage(memory_report(REPORT).expect("relevé")).expect("occupation");
        assert_eq!(
            usage,
            MemoryUsage {
                ram: Region {
                    used: 2152,
                    size: 96 * 1024
                },
                flash: Region {
                    used: 19004,
                    size: 512 * 1024
                },
            }
        );
        assert_eq!(board_mismatch(&usage, 96, 512), None);
        assert!(board_mismatch(&usage, 64, 512).is_some());
    }

    #[test]
    fn sums_ram_regions_and_ignores_others() {
        let report = "Memory region         Used Size  Region Size  %age Used
          CCMRAM:          0 GB        64 KB      0.00%
             RAM:       12 KB       128 KB      9.38%
           FLASH:        1 MB         1 MB    100.00%
          BKPRAM:          0 GB         4 KB      0.00%
";
        let usage = parse_memory_usage(report).expect("occupation");
        assert_eq!(usage.ram.size, 192 * 1024);
        assert_eq!(usage.ram.used, 12 * 1024);
        assert_eq!(usage.flash.used, 1 << 20);
    }

    #[test]
    fn report_without_flash_is_rejected() {
        let report =
            "Memory region         Used Size  Region Size  %age Used\n  RAM:  1 B  1 KB  0.1%\n";
        assert_eq!(parse_memory_usage(report), None);
        assert_eq!(memory_report("[100%] Built target x"), None);
    }

    #[test]
    fn missing_newlib_gets_a_hint() {
        let log = "arm-none-eabi-gcc: fatal error: cannot read spec file 'nano.specs': No such file or directory";
        assert!(repair_hint(log).is_some_and(|h| h.contains(platform::ARM_TOOLCHAIN_INSTALL)));
        assert_eq!(repair_hint("undefined reference to `main'"), None);
    }

    #[test]
    fn only_raw_cubemx_projects_have_a_target() {
        let tests = repo().join("tests");
        assert!(cubemx_toolchain_file(&tests.join("cubemx-nucleo-f401re")).is_some());
        assert!(matches!(
            plan(&tests.join("tft-demo"), OsStr::new("")),
            Plan::Unavailable(_)
        ));
    }

    #[test]
    fn target_dir_sits_next_to_sim_build() {
        let cache = Path::new("/cache");
        let project = Path::new("/p/demo");
        let target = target_dir_for(cache, project);
        assert_eq!(
            target.parent(),
            super::super::build_dir_for(cache, project).parent()
        );
        assert!(target.to_string_lossy().ends_with("-arm"));
    }

    /// Abandonner la tâche tue tout l'arbre (cmake → make → gcc).
    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_the_build_kills_the_process_tree() {
        let marker = std::env::temp_dir().join(format!("prebench-bg-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let script = format!("(sleep 1; touch '{}') & wait", marker.display());
        let args = vec!["-c".to_string(), script];
        let mut log = String::new();
        let run = run_background(
            Path::new("/bin/sh"),
            &args,
            OsStr::new("/bin:/usr/bin"),
            &mut log,
        );
        // Abandon après 200 ms, avant que le petit-enfant n'écrive le témoin.
        let _ = tokio::time::timeout(std::time::Duration::from_millis(200), run).await;
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        assert!(!marker.exists(), "le petit-enfant a survécu à l'annulation");
    }

    /// Build complet de tests/cubemx-nucleo-f401re si la chaîne ARM est là
    /// (machine de développement) ; ignoré sinon (CI).
    #[tokio::test]
    async fn builds_cubemx_project_and_reads_usage() {
        let _cpu = crate::test_cpu::shared();
        let toolchain = platform::toolchain::Toolchain::detect();
        let project = repo().join("tests").join("cubemx-nucleo-f401re");
        // Drivers/ n'est jamais versionné : absent d'un clone neuf tant que
        // CubeMX ne l'a pas régénéré (« Generate Code »).
        if !project
            .join("Drivers")
            .join("STM32F4xx_HAL_Driver")
            .is_dir()
        {
            eprintln!("Drivers/ absent (régénérer avec CubeMX) : test ignoré");
            return;
        }
        let Plan::Ready {
            toolchain_file,
            search_path,
        } = plan(&project, &toolchain.search_path)
        else {
            eprintln!("chaîne ARM absente : test ignoré");
            return;
        };
        let Some(cmake) = toolchain.path_of(platform::toolchain::ToolKind::Cmake) else {
            return;
        };
        let cache = std::env::temp_dir().join(format!("prebench-target-{}", std::process::id()));
        let dir = target_dir_for(&cache, &project);
        let first = build(cmake, &project, &dir, &toolchain_file, &search_path)
            .await
            .expect("build ARM");
        assert_eq!(first.ram.size, 96 * 1024);
        assert_eq!(first.flash.size, 512 * 1024);
        assert!(first.flash.used > 0 && first.ram.used > 0);
        // Sans modification : pas d'édition de liens, relevé gardé.
        let second = build(cmake, &project, &dir, &toolchain_file, &search_path)
            .await
            .expect("build ARM sans changement");
        assert_eq!(first, second);
        let _ = std::fs::remove_dir_all(&cache);
    }
}
