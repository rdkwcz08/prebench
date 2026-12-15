<!--
  app/ui/lib/TargetMemory.svelte — Jauge mémoire de la vraie cible, dans la
  barre d'état (section 14, étape 11 ; charte, section 5).
  Occupation RAM et flash donnée par l'éditeur de liens, rapportée à la carte :
  barre de 40 × 6 px et pourcentage ; avertissement à partir de 80 %
  (`--pb-warn`, triangle), dépassement au-delà de 100 % (`--pb-conflict`,
  cercle barré). La couleur est toujours doublée par l'icône.
-->
<script lang="ts">
  import { bench } from './bench.svelte';
  import { memorySize, percent } from './format';
  import type { MemoryRegion } from './types';
  import Icon from './ui/Icon.svelte';

  const WARN = 0.8;

  type Gauge = { label: string; ratio: number; level: 'normal' | 'warn' | 'over'; title: string };

  function gauge(label: string, region: MemoryRegion | null, total: number): Gauge | null {
    if (region === null || total <= 0) return null;
    const ratio = region.used / total;
    const level = ratio > 1 ? 'over' : ratio >= WARN ? 'warn' : 'normal';
    const what = label === 'RAM' ? 'RAM' : 'Flash';
    let title = `${what} de la vraie cible : ${memorySize(region.used)} sur ${memorySize(total)} (${percent(ratio)}), mesurée par l'éditeur de liens, tas et pile réservés compris.`;
    if (level === 'warn') title += ' Plus de 80 % : peu de marge sur la vraie carte.';
    if (level === 'over') title += ' Dépassement : le firmware ne tiendra pas sur la vraie carte. Réduisez les tampons ou le code.';
    return { label, ratio, level, title };
  }

  const m = $derived(bench.targetMemory);
  const gauges = $derived(
    m?.state === 'ok'
      ? [gauge('RAM', m.ram, m.ram_total), gauge('Flash', m.flash, m.flash_total)].filter((g) => g !== null)
      : [],
  );
</script>

{#if m}
  <span class="target">
    {#if gauges.length > 0}
      <!-- « Cible » : à ne pas confondre avec la RAM du firmware sur l'ordinateur. -->
      <span>Cible</span>
      {#if m.message}
        <span class="mismatch" title={m.message}><Icon name="warn" /></span>
      {/if}
      {#each gauges as g (g.label)}
        <span
          class="gauge {g.level}"
          title={bench.targetMeasuring ? `${g.title} Nouvelle mesure en cours.` : g.title}
        >
          {g.label}
          <span class="bar" style:--part={Math.min(g.ratio, 1).toFixed(2)}><span class="fill"></span></span>
          {#if g.level === 'warn'}<Icon name="warn" />{:else if g.level === 'over'}<Icon name="error" />{/if}
          <span class="data pct">{percent(g.ratio)}</span>
        </span>
      {/each}
    {:else if m.state === 'building'}
      <span>Mesure de la cible en cours</span>
    {:else if m.state === 'unavailable'}
      <span title={m.message ?? ''}>Jauge mémoire indisponible</span>
    {:else if m.state === 'missing'}
      <span title={m.message ?? ''}>Jauge mémoire : chaîne ARM absente</span>
    {:else if m.state === 'error'}
      <span class="failed" title={m.message ?? ''}><Icon name="warn" />Jauge mémoire en échec</span>
    {/if}
  </span>
{/if}

<style>
  .target {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .gauge,
  .failed,
  .mismatch {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .gauge :global(.icon),
  .failed :global(.icon),
  .mismatch :global(.icon) {
    width: 12px;
    height: 12px;
  }
  .bar {
    position: relative;
    width: 40px;
    height: 6px;
    border: 1px solid var(--pb-line);
    overflow: hidden;
  }
  .fill {
    position: absolute;
    inset: 0;
    background: var(--pb-text-quiet);
    transform: scaleX(var(--part));
    transform-origin: left;
  }
  .pct {
    min-width: 5ch;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .warn,
  .failed,
  .mismatch {
    color: var(--pb-warn);
  }
  .warn .fill {
    background: var(--pb-warn);
  }
  .over {
    color: var(--pb-conflict);
  }
  .over .fill {
    background: var(--pb-conflict);
  }
</style>
