// app/tests-ui/image.spec.ts — Paillasse en image, SVG et PNG (phase 3, avant l'étape 11).
//
// Image composée par l'interface (benchImage.ts) et transmise au cœur
// (export_image, base64) : SVG autonome (styles recopiés, aucune classe),
// thème clair même quand l'app est en sombre, noms affichés et notes en
// texte, sans la sélection ; PNG à deux pixels par unité du tapis. Le SVG
// est ensuite affiché seul dans une page vierge : carte et composants visibles.

import { demoProject, expect, test } from './fixture';

type Call = { name: string; data: string };

const decode = (b64: string): Buffer => Buffer.from(b64, 'base64');

test('image SVG : autonome, thème clair, noms affichés et notes, sans la sélection', async ({ bench, browser }) => {
  const { page } = bench;
  const p = demoProject() as Record<string, unknown> & { instances: Record<string, unknown>[] };
  await bench.respond('open_project', {
    ...p,
    instances: p.instances.map((i) => (i.id === 'ssd1306' ? { ...i, name: 'OLED' } : i)),
    notes: [{ text: 'Alimentation 3V3', pos: [96, 24] }],
    wires: [{ from: 'ssd1306.SDA', to: 'board.CN5:9' }],
  });
  await bench.emit('project:changed', { project: true, views: [], models: [] });
  await page.emulateMedia({ colorScheme: 'dark' });
  // Un fil sélectionné : la sélection ne doit pas apparaître dans l'image.
  await page.locator('[data-wire="0"] .hit').dispatchEvent('pointerdown');

  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('combobox').fill('image svg');
  await page.keyboard.press('Enter');
  await expect.poll(() => bench.calls('export_image')).toHaveLength(1);
  const [call] = (await bench.calls('export_image')) as Call[];
  expect(call?.name).toBe('paillasse-blinky-stm32-hal.svg');
  const svg = decode(call?.data ?? '').toString('utf8');

  expect(svg.startsWith('<svg xmlns="http://www.w3.org/2000/svg"')).toBe(true);
  expect(svg).not.toMatch(/class="/); // styles recopiés, aucune classe de Svelte
  expect(svg.toLowerCase()).toContain('fill="#b9cdd0"'); // tapis du thème clair (charte 2.2), app en sombre
  expect(svg).toContain('>OLED</text>');
  expect(svg).toContain('>Alimentation 3V3</text>');
  expect(svg).not.toContain('class="selected"');
  // L'app est restée en thème sombre.
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');

  // Affiché seul : la carte et les composants sont là (image non vide).
  const blank = await browser.newPage();
  await blank.setContent(`<body style="margin:0">${svg}</body>`);
  const box = await blank.locator('svg').first().boundingBox();
  expect(box?.width ?? 0).toBeGreaterThan(400);
  const inner = await blank.locator('svg svg').count();
  expect(inner).toBeGreaterThan(5); // carte, fils, vues, pastilles
  await blank.close();
});

test('image PNG : en-tête PNG, deux pixels par unité, depuis le menu du projet', async ({ bench }) => {
  const { page } = bench;
  await page.getByTitle('Ouvrir ou créer un projet').click();
  await page.getByRole('dialog', { name: 'Projet' }).getByRole('button', { name: 'Exporter en PNG…' }).click();
  await expect.poll(() => bench.calls('export_image')).toHaveLength(1);
  const [call] = (await bench.calls('export_image')) as Call[];
  expect(call?.name).toBe('paillasse-blinky-stm32-hal.png');
  const png = decode(call?.data ?? '');
  expect(png.subarray(1, 4).toString('ascii')).toBe('PNG');
  const width = png.readUInt32BE(16);
  const height = png.readUInt32BE(20);
  expect(width % 2).toBe(0);
  expect(width).toBeGreaterThan(800);
  expect(height).toBeGreaterThan(400);
});
