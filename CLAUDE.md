# CLAUDE.md — Règles pour l'IA

La référence unique du projet est [docs/cahier-des-charges.md](docs/cahier-des-charges.md). Lis d'abord les sections 1, 2 et 16, puis celle de la tâche. Ce fichier n'en est qu'un résumé : en cas d'écart, le cahier des charges fait foi.

## Contexte

- Prebench simule une carte Nucleo (STM32) ou ESP32 et ses composants. On simule au niveau de l'API (shims), jamais le cœur du microcontrôleur.
- L'utilisateur est ingénieur en électronique embarquée, sur MacBook Apple Silicon avec VS Code. Il est à l'aise en C embarqué et en HTML/CSS/JS.
- Les décisions D1 à D16 (section 2) **ne se rediscutent pas**. Si une demande les contredit, signale-le avant d'agir.
- Précise toujours la phase (section 14) et la section concernée.

## Contrats v1 (phase 0) — toute modification incompatible est une rupture de version

| Contrat | Fichier |
| --- | --- |
| Protocole firmware ↔ app | `docs/protocol.md` |
| API libvmcu | `libvmcu/include/vmcu.h` |
| Interface des composants | `components/component-api.d.ts`, `components/manifest.schema.json` |
| Format des cartes | `boards/board.schema.json` |
| Format de projet | `docs/prebench.schema.json` (`prebench.toml`) |

## Règles d'architecture (16.2)

1. NE DOIT PAS simuler le cœur, l'horloge ou les registres d'un microcontrôleur.
2. Tout appel d'un shim passe par l'API `vmcu_*` ; aucun shim ne parle directement au socket.
3. Tout le temps (millis, micros, délais) passe par libvmcu.
4. Chaque message du protocole porte l'identifiant de carte ; le chemin critique n'utilise jamais de JSON.
5. Les gros flux passent par la mémoire partagée, jamais par le socket.
6. Aucune API système hors de `platform/` (Rust) et `vmcu_platform_*.c` (C).
7. Aucun composant codé en dur dans le cœur : tout composant est un dossier `components/<id>/`.
8. Les modèles de composants n'ont accès ni au disque, ni au réseau, ni au système.
9. Le cœur Rust ne poll jamais : tout est événementiel.
10. Une fonction de framework non simulée compile et avertit ; elle ne provoque jamais d'erreur de lien.
11. Tout tampon est borné.

## Qualité attendue (16.3)

- Code complet, prêt à copier-coller, chemin du fichier en tête.
- Architecture propre et minimale : aucune dépendance ajoutée sans justification.
- Compatible macOS et Windows ; toute différence de comportement est signalée.
- C : C11, compilable avec clang et MinGW-w64, sans extension MSVC.
- Rust : `cargo clippy` sans avertissement ; erreurs typées, aucun `unwrap()` dans le cœur.
- TypeScript : mode strict.
- Tests : chaque shim est accompagné d'un firmware d'exemple qui l'exerce.
- Commentaires et messages de l'interface en français ; identifiants de code en anglais.
- Aucune fonctionnalité absente du cahier des charges sans demande explicite.

## Dépôts et publication (12.5)

- `prebench-dev` (privé) : travail quotidien. `prebench` (public) : un commit « Release vX.Y.Z » par version, publié par `./release.sh vX.Y.Z`.
- Clone public utilisé par `release.sh` : `../prebench`, dossier voisin du dépôt privé (variable `PREBENCH_PUBLIC_DIR` pour un autre emplacement).
- Les fichiers internes sont marqués `export-ignore` dans `.gitattributes`. Aucun secret dans le dépôt : clé de l'updater et tokens vont uniquement dans les secrets GitHub.
- CI privée (`ci.yml`, quota GitHub Actions presque épuisé) : aucun déclenchement automatique. Pendant le travail, tests en local sur Mac. CI (Linux + Windows) seulement à la demande (`gh workflow run ci.yml --ref main`) : avant une release (exigée par `release.sh` ; `PREBENCH_SKIP_WINDOWS_CI=1` est un contournement exceptionnel, conditions dans `release.sh`, à signaler dans le compte rendu) ou quand le code propre à Windows change. Les autres commits portent `[skip ci]`. Un seul push par étape terminée. Linux exécute aussi `--verifier-installation` sur l'app compilée. Release publique (`release.yml`, exécuté seulement dans `rdkwcz08/prebench`) : macOS arm64 + Windows x64.
- `./release.sh vX.Y.Z --oui` publie sans la question de confirmation (session non interactive). L'IA ne l'utilise que si l'utilisateur a demandé de publier cette version précise, après un `--dry-run` propre et une CI Windows réussie sur le commit ; elle le signale dans le compte rendu. Sinon, elle lance `--dry-run` et laisse l'utilisateur publier.

## Économie d'usage

- Pendant le travail : tests ciblés (le module ou le shim touché). Suite complète une seule fois, avant le commit.
- Ne pas relire les gros fichiers ni les journaux (CI, build) en entier : `grep`, `sed -n`, `tail`, filtrer les erreurs.
- Comptes rendus courts : ce qui a changé, ce que l'utilisateur doit tester, décisions à prendre.

## Commandes du cœur appelées par l'interface

Une nouvelle commande `#[tauri::command]` se déclare à trois endroits, sinon Tauri la refuse dans la vraie app alors que les tests de l'interface passent : `generate_handler!` (`app/src-tauri/src/lib.rs`), `COMMANDS` (`app/src-tauri/build.rs`) et `allow-<commande>` dans `app/src-tauri/capabilities/default.json`. Le test `cargo test --test acl` le vérifie ; l'imitation de Tauri des tests de l'interface applique la même liste.

## Vérifications locales

```sh
# En-tête C11
printf '#include "vmcu.h"\nint main(void){return 0;}\n' | clang -std=c11 -Wall -Wextra -Wpedantic -Werror -Ilibvmcu/include -x c - -fsyntax-only
# Schémas, cartes, manifestes, projets
python3 .github/scripts/validate_contracts.py      # nécessite jsonschema
# Modèles de composants (TypeScript strict)
npx -p typescript@5.6.3 tsc -p components/tsconfig.json
```
## Interface et design

Avant toute modification de l'interface (app/ui, vues des composants, icônes, couleurs, textes affichés), utilise le skill `prebench-design` : il impose la charte `docs/design.md` et la maquette `docs/design/maquette-ecran-principal.html`. Aucune couleur, taille ou espacement hors charte ; les deux thèmes doivent fonctionner.
