<!--
  app/ui/lib/CommandPalette.svelte — Palette de commandes Cmd/Ctrl+K (section 10.6 ; charte,
  « Palette de commandes »).
  Dialogue flottant en haut de la fenêtre : champ de recherche, puis une ligne de
  28 px par commande disponible (libellé, puis le raccourci en chasse fixe ou la
  famille en texte secondaire). Recherche sans casse ni accents, sur tous les
  mots ; les libellés qui commencent par la recherche passent devant.
  Clavier : Haut et Bas choisissent, Entrée exécute, Échap referme ; le focus
  revient là où il était. Un clic en dehors referme aussi.
  Seules les commandes possibles à cet instant sont listées (App.svelte).
-->
<script lang="ts" module>
  export type Command = {
    id: string;
    label: string;
    /** Famille, affichée à droite quand il n'y a pas de raccourci (« Composant »…). */
    group: string;
    shortcut?: string;
    /** Mots de recherche en plus du libellé (identifiant d'un composant…). */
    keywords?: string;
    run: () => void;
  };
</script>

<script lang="ts">
  import { tick } from 'svelte';

  let { commands, open = $bindable(false) }: { commands: Command[]; open?: boolean } = $props();

  let query = $state('');
  let active = $state(0);
  let input: HTMLInputElement | undefined = $state();
  let list: HTMLUListElement | undefined = $state();
  let returnFocus: HTMLElement | null = null;

  /** Minuscules sans accents. */
  const fold = (s: string): string =>
    s
      .normalize('NFD')
      .replace(/[̀-ͯ]/g, '')
      .toLowerCase();

  const results = $derived.by(() => {
    const words = fold(query).split(/\s+/).filter(Boolean);
    if (words.length === 0) return commands;
    const q = words.join(' ');
    const scored: [number, Command][] = [];
    commands.forEach((c, i) => {
      const label = fold(c.label);
      const text = `${label} ${fold(c.group)} ${fold(c.keywords ?? '')}`;
      if (!words.every((w) => text.includes(w))) return;
      // Début du libellé, puis début d'un mot du libellé, puis le reste ; ordre d'origine ensuite.
      const rank = label.startsWith(q) ? 0 : label.split(/\s+/).some((w) => w.startsWith(words[0] ?? '')) ? 1 : 2;
      scored.push([rank * 1000 + i, c]);
    });
    return scored.sort((a, b) => a[0] - b[0]).map(([, c]) => c);
  });

  const current = $derived(results[active]);

  /** Ouvre la palette ; le focus reviendra à l'élément actif. */
  export async function show(): Promise<void> {
    returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    query = '';
    active = 0;
    open = true;
    await tick();
    input?.focus();
  }

  function close(): void {
    open = false;
    returnFocus?.focus();
  }

  function run(c: Command | undefined): void {
    if (c === undefined) return;
    close();
    c.run();
  }

  async function move(delta: number): Promise<void> {
    const n = results.length;
    if (n === 0) return;
    active = (active + delta + n) % n;
    await tick();
    list?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }

  function onkeydown(e: KeyboardEvent): void {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      void move(1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      void move(-1);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      run(results[active]);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      close();
    }
  }

  function onbackdrop(e: PointerEvent): void {
    if (e.target === e.currentTarget) close();
  }

  $effect(() => {
    void query;
    active = 0;
  });
</script>

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="backdrop" onpointerdown={onbackdrop}>
    <div class="palette" role="dialog" aria-modal="true" aria-label="Palette de commandes">
      <input
        bind:this={input}
        bind:value={query}
        {onkeydown}
        type="text"
        role="combobox"
        aria-expanded="true"
        aria-controls="palette-list"
        aria-activedescendant={current ? `palette-${current.id}` : undefined}
        aria-label="Rechercher une commande ou un composant"
        placeholder="Rechercher une commande ou un composant"
        autocomplete="off"
        spellcheck="false"
      />
      <ul bind:this={list} id="palette-list" role="listbox" aria-label="Commandes">
        {#each results as c, i (c.id)}
          <li
            id="palette-{c.id}"
            role="option"
            aria-selected={i === active}
            onpointermove={() => (active = i)}
            onclick={() => run(c)}
            onkeydown={() => undefined}
          >
            <span class="label">{c.label}</span>
            {#if c.shortcut}
              <kbd class="data">{c.shortcut}</kbd>
            {:else}
              <span class="group">{c.group}</span>
            {/if}
          </li>
        {:else}
          <li class="empty">Aucune commande ne correspond. Essayez un autre mot.</li>
        {/each}
      </ul>
    </div>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding: 64px 16px 16px;
  }
  .palette {
    width: min(560px, 100%);
    max-height: min(420px, calc(100vh - 96px));
    display: flex;
    flex-direction: column;
    border: 1px solid var(--pb-line);
    border-radius: 6px;
    background: var(--pb-panel);
    box-shadow: var(--pb-shadow);
    overflow: hidden;
  }
  input {
    height: 40px;
    padding: 0 12px;
    border: 0;
    border-bottom: 1px solid var(--pb-line);
    background: transparent;
    color: var(--pb-text);
    font: inherit;
    font-size: 15px;
    outline: none;
  }
  /* Focus visible (charte 9) : soulignement de 2 px, sans décaler la liste. */
  input:focus-visible {
    box-shadow: inset 0 -2px 0 var(--pb-accent);
  }
  input::placeholder {
    color: var(--pb-text-quiet);
  }
  ul {
    margin: 0;
    padding: 4px 0;
    list-style: none;
    overflow-y: auto;
  }
  li {
    height: 28px;
    padding: 0 12px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    cursor: pointer;
    font-size: 13px;
  }
  li[aria-selected='true'] {
    background: color-mix(in srgb, var(--pb-accent) 14%, transparent);
  }
  .label {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .group {
    flex: none;
    color: var(--pb-text-quiet);
    font-size: 12px;
  }
  kbd {
    flex: none;
    padding: 0 4px;
    border: 1px solid var(--pb-line);
    border-radius: 3px;
    color: var(--pb-text-quiet);
    font-size: 11px;
    line-height: 16px;
  }
  .empty {
    color: var(--pb-text-quiet);
    cursor: default;
  }
</style>
