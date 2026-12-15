// app/tests-ui/wiring.spec.ts — Export de la liste de câblage et de la nomenclature
// (phase 3, étape 10 ; section 10.5).
//
// Markdown transmis au cœur (export_wiring), qui ouvre « Enregistrer sous » :
// nomenclature regroupée avec les paramètres utiles à l'achat, câblage par
// composant avec repère et nom MCU, connecteur des broches en double (GND),
// noms affichés ; depuis la palette et le menu du projet.

import { demoProject, expect, test } from './fixture';

type Json = Record<string, unknown>;

function project(): Json {
  const p = demoProject() as Json & { instances: Json[] };
  const led = { type: 'led', params: { color: 'red' }, pos: [600, 400] };
  const instances = p.instances.map((i) => (i.id === 'ssd1306' ? { ...i, name: 'OLED' } : i));
  instances.push({ ...led, id: 'led1', name: 'Témoin' }, { ...led, id: 'led2', pos: [648, 400] });
  return {
    ...p,
    instances,
    wires: [
      { from: 'ssd1306.SDA', to: 'board.CN5:9' },
      { from: 'ssd1306.SCL', to: 'board.CN5:10' },
      { from: 'ssd1306.GND', to: 'board.CN6:6' },
      { from: 'ssd1306.VCC', to: 'board.CN6:4' },
      { from: 'led1.A', to: 'board.CN5:3' },
      { from: 'led1.K', to: 'led2.A' },
    ],
  };
}

test('liste de câblage : nomenclature et câblage par composant, depuis la palette', async ({ bench }) => {
  const { page } = bench;
  await bench.respond('open_project', project());
  await bench.emit('project:changed', { project: true, views: [], models: [] });
  await expect(page.locator('[data-component="led2"]')).toHaveCount(1);

  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('combobox').fill('cablage');
  await page.keyboard.press('Enter');
  await expect.poll(() => bench.calls('export_wiring')).toHaveLength(1);
  const [call] = (await bench.calls('export_wiring')) as { name: string; text: string }[];
  expect(call?.name).toBe('cablage-blinky-stm32-hal.md');
  const md = call?.text ?? '';

  // En-tête et carte.
  expect(md).toContain('# Liste de câblage : blinky-stm32-hal');
  expect(md).toContain('Carte : Nucleo-F401RE (STM32F401RE).');
  // Nomenclature : deux LED rouges regroupées, l'OLED avec ses caractéristiques d'achat.
  expect(md).toMatch(/\| 2 \| LED \| Couleur : rouge \| Témoin \(led1\), led2 \|/);
  expect(md).toContain('| 1 | Écran OLED SSD1306 | Adresse I2C : 0x3C ; Résolution : 128 × 64 ; Couleur : blanc | OLED (ssd1306) |');
  expect(md).toContain('Plus 6 fils Dupont et la carte Nucleo-F401RE.');
  // Câblage : repère et nom MCU ; connecteur pour une broche en double (GND).
  expect(md).toContain('### OLED (ssd1306), Écran OLED SSD1306');
  expect(md).toContain('- SDA → D14 / PB9');
  expect(md).toContain('- SCL → D15 / PB8');
  expect(md).toMatch(/- GND → GND \(CN6, broche 6\)/);
  // Ordre des broches du manifeste (GND, VCC, SCL, SDA), pas celui du fichier.
  expect(md.indexOf('- GND → GND')).toBeLessThan(md.indexOf('- SDA → D14'));
  // Fil entre deux composants : visible des deux côtés, nom affiché compris.
  expect(md).toContain('### Témoin (led1), LED');
  expect(md).toContain('- A → D10 / PB6');
  expect(md).toContain('- K → led2.A');
  expect(md).toContain('- A → led1.K (Témoin)');
  // Composant posé mais non câblé.
  expect(md).toMatch(/Non câblés : .*mpu6050.*\./);
  expect(md).not.toContain('### mpu6050');
  // Sigles gardés : « BGR (le plus courant) », « GRB (WS2812) ».
  expect(md).toContain('Ordre des couleurs de la dalle : BGR (le plus courant)');
  expect(md).toContain('Ordre des couleurs : GRB (WS2812)');
  // Les composants intégrés à la carte (LD2, B1) ne sont pas à acheter.
  expect(md).not.toContain('LD2');
});

test('liste de câblage : depuis le menu du projet', async ({ bench }) => {
  const { page } = bench;
  await page.getByTitle('Ouvrir ou créer un projet').click();
  const menu = page.getByRole('dialog', { name: 'Projet' });
  await expect(menu.getByRole('heading', { name: 'Ce projet' })).toBeVisible();
  await menu.getByRole('button', { name: 'Exporter la liste de câblage…' }).click();
  await expect(menu).toHaveCount(0);
  await expect.poll(() => bench.calls('export_wiring')).toHaveLength(1);
});

test('export qui échoue : bannière avec la cause et Journal, jamais en silence', async ({ bench }) => {
  const { page } = bench;
  await bench.respond('export_wiring', { __error: "accès refusé au dossier du projet" });
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('combobox').fill('cablage');
  await page.keyboard.press('Enter');
  const banner = page.getByText(
    "Export de la liste de câblage impossible : accès refusé au dossier du projet. Réessayez ; si l'erreur revient, signalez-la avec ce message.",
  );
  await expect(banner).toBeVisible();
  await page.getByRole('tab', { name: 'Journal' }).click();
  await expect(page.getByRole('tabpanel')).toContainText(
    'export de la liste de câblage impossible : accès refusé au dossier du projet',
  );
  await page.getByRole('button', { name: 'Fermer' }).click();
  await expect(banner).toHaveCount(0);
});
