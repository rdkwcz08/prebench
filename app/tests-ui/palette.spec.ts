// app/tests-ui/palette.spec.ts — Palette de commandes Cmd/Ctrl+K (phase 3, étape 9 ; section 10.6).
//
// Ouverture au clavier (même depuis un champ), recherche sans casse ni
// accents, Haut/Bas et Entrée, Échap qui rend le focus, clic en dehors,
// seules les commandes possibles à cet instant, ajout d'un composant.

import { expect, test } from './fixture';

type Saved = { components: { id: string; type: string }[] };

test('palette : ouverture, recherche, ajout d’un composant au clavier', async ({ bench }) => {
  const { page } = bench;
  const dialog = page.getByRole('dialog', { name: 'Palette de commandes' });
  await expect(dialog).toHaveCount(0);

  await page.keyboard.press('ControlOrMeta+k');
  const search = dialog.getByRole('combobox', { name: 'Rechercher une commande ou un composant' });
  await expect(search).toBeFocused();
  // Simulation arrêtée : ni « Réinitialiser » ni « Arrêter la simulation ».
  await expect(dialog.getByRole('option', { name: /Démarrer la simulation/ })).toBeVisible();
  await expect(dialog.getByRole('option', { name: /Réinitialiser/ })).toHaveCount(0);
  await expect(dialog.getByRole('option', { name: /Arrêter la simulation/ })).toHaveCount(0);

  // Recherche par l'identifiant du composant ; Entrée ajoute le premier.
  await search.fill('ws2812');
  await expect(dialog.getByRole('option').first()).toContainText('Ajouter : Ruban de LED WS2812');
  await expect(dialog.getByRole('option').first()).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('Enter');
  await expect(dialog).toHaveCount(0);
  await expect
    .poll(async () => ((await bench.calls('save_bench')) as Saved[]).at(-1)?.components.map((c) => c.type))
    .toContain('ws2812');
  await expect(page.locator('main.bench')).toHaveClass(/editing/);
});

test('palette : sans accents, Haut et Bas, Échap rend le focus, clic en dehors', async ({ bench }) => {
  const { page } = bench;
  const dialog = page.getByRole('dialog', { name: 'Palette de commandes' });
  const fit = page.getByRole('button', { name: 'Ajuster la vue' });
  await fit.focus();
  await page.keyboard.press('ControlOrMeta+k');
  const search = dialog.getByRole('combobox');

  // « theme sombre » trouve « Passer au thème sombre » (accent ignoré).
  await search.fill('theme sombre');
  await expect(dialog.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');

  // Haut et Bas : la sélection boucle sur la liste.
  await page.keyboard.press('ControlOrMeta+k');
  await search.fill('afficher');
  const options = dialog.getByRole('option');
  const n = await options.count();
  expect(n).toBeGreaterThan(2);
  await page.keyboard.press('ArrowDown');
  await expect(options.nth(1)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  await expect(options.nth(n - 1)).toHaveAttribute('aria-selected', 'true');

  // Rien ne correspond : une phrase qui dit quoi faire.
  await search.fill('zzzz');
  await expect(dialog).toContainText('Aucune commande ne correspond. Essayez un autre mot.');

  // Échap : fermée, le focus revient au bouton.
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(fit).toBeFocused();

  // Clic en dehors : fermée aussi.
  await page.keyboard.press('ControlOrMeta+k');
  await expect(dialog).toBeVisible();
  await page.mouse.click(10, 700);
  await expect(dialog).toHaveCount(0);
});

test('palette : ouverte depuis un champ, commandes de simulation en cours', async ({ bench }) => {
  const { page } = bench;
  await bench.emit('sim:status', { state: 'running', message: 'En cours' });
  await bench.emit('sim:uart-config', { id: 2, baud: 115200 });
  await bench.emit('sim:uart', { id: 2, data: Array.from(new TextEncoder().encode('prêt\r\n')) });
  await page.getByRole('textbox', { name: 'Texte à envoyer' }).focus();
  await page.keyboard.press('ControlOrMeta+k');
  const dialog = page.getByRole('dialog', { name: 'Palette de commandes' });
  await expect(dialog).toBeVisible();
  await dialog.getByRole('combobox').fill('pause');
  await expect(dialog.getByRole('option').first()).toContainText('Mettre en pause');
  await expect(dialog.getByRole('option').first()).toContainText('Espace');
  await dialog.getByRole('combobox').fill('reinit');
  await dialog.getByRole('option', { name: /Réinitialiser/ }).click();
  await expect.poll(() => bench.calls('reset_simulation')).toHaveLength(1);
});
