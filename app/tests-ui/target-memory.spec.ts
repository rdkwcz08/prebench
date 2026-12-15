// app/tests-ui/target-memory.spec.ts — Jauge mémoire de la vraie cible (phase 3, étape 11).

import { expect, test } from './fixture';

const KO = 1024;

function measured(ramUsed: number, flashUsed: number, message: string | null = null) {
  return {
    state: 'ok',
    ram: { used: ramUsed, size: 96 * KO },
    flash: { used: flashUsed, size: 512 * KO },
    ram_total: 96 * KO,
    flash_total: 512 * KO,
    message,
    install: null,
    install_size: null,
  };
}

const EMPTY = { ram: null, flash: null, ram_total: 96 * KO, flash_total: 512 * KO, install: null, install_size: null };

test('jauge : pourcentages et seuils à 80 % et 100 %', async ({ bench }) => {
  const footer = bench.page.locator('footer');
  // 2 152 o de RAM (2,2 %), flash à 85 % : avertissement doublé d'un triangle.
  await bench.emit('target:memory', measured(2152, Math.round(512 * KO * 0.85)));
  const ram = footer.locator('.gauge', { hasText: 'RAM' });
  const flash = footer.locator('.gauge', { hasText: 'Flash' });
  await expect(footer).toContainText('Cible');
  await expect(ram.locator('.pct')).toHaveText('2,2 %');
  await expect(ram).toHaveClass(/normal/);
  await expect(flash.locator('.pct')).toHaveText('85 %');
  await expect(flash).toHaveClass(/warn/);
  await expect(flash.locator('.icon')).toHaveCount(1);
  await expect(ram).toHaveAttribute('title', /2,1 Ko sur 96 Ko/);

  // RAM au-delà de 100 % : dépassement, cercle barré.
  await bench.emit('target:memory', measured(100 * KO, 1000));
  await expect(ram).toHaveClass(/over/);
  await expect(ram.locator('.pct')).toHaveText('104 %');
  await expect(ram).toHaveAttribute('title', /Dépassement/);

  // Nouvelle mesure, puis abandon : l'affichage précédent reste.
  await bench.emit('target:memory', { state: 'building', ...EMPTY, message: null });
  await expect(ram.locator('.pct')).toHaveText('104 %');
  await bench.emit('target:memory', { state: 'cancelled', ...EMPTY, message: null });
  await expect(ram.locator('.pct')).toHaveText('104 %');
});

test('jauge indisponible pour un projet non CubeMX', async ({ bench }) => {
  await bench.emit('target:memory', {
    state: 'unavailable',
    ...EMPTY,
    message: 'projet non CubeMX : pas de vraie cible à compiler',
  });
  await expect(bench.page.locator('footer')).toContainText('Jauge mémoire indisponible');
  await expect(bench.page.locator('footer .gauge')).toHaveCount(0);
});

test('chaîne ARM absente : commande et taille, bannière masquable', async ({ bench }) => {
  const { page } = bench;
  await bench.emit('target:memory', {
    state: 'missing',
    ...EMPTY,
    message: 'arm-none-eabi-gcc introuvable : la simulation fonctionne sans',
    install: 'brew install --cask gcc-arm-embedded',
    install_size: 'environ 1 Go',
  });
  await expect(page.locator('footer')).toContainText('Jauge mémoire : chaîne ARM absente');
  await expect(page.getByText(/Chaîne ARM introuvable.*environ 1 Go/)).toBeVisible();
  await expect(page.locator('pre.command', { hasText: 'brew install --cask gcc-arm-embedded' })).toBeVisible();
  await page.getByRole('button', { name: 'Plus tard' }).click();
  await expect(page.getByText(/Chaîne ARM introuvable/)).toHaveCount(0);
});
