// app/ui/lib/wiring.ts — Liste de câblage et nomenclature pour le vrai matériel
// (section 10.5 ; phase 3, étape 10).
//
// Markdown lisible tel quel, pour câbler la vraie paillasse un composant à la
// fois :
//   - nomenclature : composants identiques regroupés, quantité, paramètres
//     utiles à l'achat (paramètres scalaires du manifeste : couleur,
//     résolution, adresse I2C, nombre de LED…) ;
//   - câblage regroupé par composant (nom affiché, sinon l'identifiant) : une
//     ligne par fil, « SDA → D14 / PB9 » (repère de la sérigraphie, puis nom
//     MCU) ; une broche présente plusieurs fois sur la carte (GND, 3V3) donne
//     aussi son connecteur, « GND → GND (CN6, broche 6) » ; un fil vers un autre
//     composant donne sa broche, « K → B1.2 (Bouton) » ;
//   - fils entre deux broches de la carte, s'il y en a.
// Les composants intégrés à la carte (LD2, B1) ne sont ni achetés ni câblés.

import { fr, hex } from './format';
import type { Pad } from './geometry';
import type { Manifest, ParamMap, ProjectView, ScalarParamDef, Wire } from './types';
import { VALUE_WORD } from './words';

/** Ce que l'export lit d'une instance (Instance de bench.svelte.ts). */
export interface WiringInstance {
  id: string;
  type: string;
  name: string;
  onboard: boolean;
  params: ParamMap;
  manifest: Manifest | undefined;
}

export interface WiringInput {
  project: ProjectView;
  pads: Pad[];
  instances: WiringInstance[];
  wires: Wire[];
  /** Nom du projet (dossier). */
  projectName: string;
  /** « 0.2.5 ». */
  version: string;
  date: Date;
}

/** « OLED (oled1) » ou « oled1 ». */
function who(inst: WiringInstance): string {
  return inst.name.trim() !== '' ? `${inst.name.trim()} (${inst.id})` : inst.id;
}

/** Valeur d'un paramètre, en clair. */
function paramValue(def: ScalarParamDef | undefined, v: unknown): string {
  if (typeof v === 'number') {
    if (def?.display === 'hex') return hex(v);
    return `${fr(v, 2)}${def?.unit ? ` ${def.unit}` : ''}`;
  }
  if (typeof v === 'boolean') return v ? 'oui' : 'non';
  const s = String(v);
  const size = /^(\d+)x(\d+)$/.exec(s);
  if (size) return `${size[1]} × ${size[2]}`;
  return lowerFirst(VALUE_WORD[s] ?? s);
}

/** « Rouge » -> « rouge » ; un sigle (« BGR », « GRB (WS2812) ») reste tel quel. */
function lowerFirst(w: string): string {
  const second = w.charAt(1);
  return second !== '' && second === second.toLowerCase() ? w.charAt(0).toLowerCase() + w.slice(1) : w;
}

/** Paramètres utiles à l'achat : tous les paramètres scalaires du manifeste, dans son ordre. */
function purchaseParams(inst: WiringInstance): string[] {
  const out: string[] = [];
  for (const [key, def] of Object.entries(inst.manifest?.params ?? {})) {
    if (def.type === 'table') continue;
    const v = inst.params[key] ?? def.default;
    if (v === undefined || v === null || v === '') continue;
    out.push(`${def.label ?? key} : ${paramValue(def as ScalarParamDef, v)}`);
  }
  return out;
}

/** Échappe le séparateur de colonnes d'un tableau Markdown. */
const cell = (s: string): string => s.replace(/\|/g, '\\|');

export function wiringMarkdown(input: WiringInput): string {
  const { project, pads, wires } = input;
  const placed = input.instances.filter((i) => !i.onboard);
  const byId = new Map(input.instances.map((i) => [i.id, i]));

  // Nombre de pastilles par signal : une broche en double (GND) donne son connecteur.
  const padCount = new Map<string, number>();
  for (const p of pads) if (p.wireable) padCount.set(p.signal, (padCount.get(p.signal) ?? 0) + 1);

  /** Extrémité côté carte : « D14 / PB9 », « GND (CN6, broche 6) ». */
  function boardEnd(endpoint: string): string {
    const pad = pads.find((p) => p.endpoint === endpoint);
    const signal = pad?.signal ?? endpoint.slice('board.'.length);
    const label = pad?.label ?? project.pins[signal]?.label ?? signal;
    const name = label !== signal ? `${label} / ${signal}` : signal;
    const twin = (padCount.get(signal) ?? 0) > 1;
    return pad && twin ? `${name} (${pad.header}, broche ${pad.index})` : name;
  }

  /** Extrémité côté composant : « oled1.SDA », avec le nom affiché s'il existe. */
  function componentEnd(endpoint: string): string {
    const dot = endpoint.indexOf('.');
    const id = endpoint.slice(0, dot);
    const pin = endpoint.slice(dot + 1);
    const inst = byId.get(id);
    const name = inst?.name.trim();
    return name ? `${id}.${pin} (${name})` : `${id}.${pin}`;
  }

  const end = (e: string): string => (e.startsWith('board.') ? boardEnd(e) : componentEnd(e));

  const lines: string[] = [];
  lines.push(`# Liste de câblage : ${input.projectName}`);
  lines.push('');
  lines.push(
    `Carte : ${project.board_name} (${project.mcu}). Exportée par Prebench ${input.version} le ${input.date.toLocaleDateString('fr-FR')}.`,
  );
  lines.push('');

  // --- Nomenclature ---------------------------------------------------------------------
  lines.push('## Nomenclature');
  lines.push('');
  if (placed.length === 0) {
    lines.push('Aucun composant sur la paillasse : seule la carte est utilisée.');
  } else {
    const groups = new Map<string, { name: string; details: string[]; ids: string[] }>();
    for (const inst of placed) {
      const details = purchaseParams(inst);
      const key = `${inst.type}|${details.join('|')}`;
      const g = groups.get(key) ?? { name: inst.manifest?.name ?? inst.type, details, ids: [] };
      g.ids.push(who(inst));
      groups.set(key, g);
    }
    lines.push('| Qté | Composant | Caractéristiques | Repères |');
    lines.push('| ---: | --- | --- | --- |');
    for (const g of [...groups.values()].sort((a, b) => a.name.localeCompare(b.name, 'fr'))) {
      lines.push(
        `| ${g.ids.length} | ${cell(g.name)} | ${cell(g.details.join(' ; ') || '—')} | ${cell(g.ids.join(', '))} |`,
      );
    }
    const dupont = wires.length;
    lines.push('');
    lines.push(`Plus ${dupont} fil${dupont > 1 ? 's' : ''} Dupont et la carte ${project.board_name}.`);
  }
  lines.push('');

  // --- Câblage par composant -------------------------------------------------------------
  lines.push('## Câblage, composant par composant');
  lines.push('');
  const done = new Set<number>();
  const unwired: string[] = [];
  for (const inst of placed) {
    const prefix = `${inst.id}.`;
    const own = wires
      .map((w, i) => ({ w, i }))
      .filter(({ w }) => w.from.startsWith(prefix) || w.to.startsWith(prefix));
    if (own.length === 0) {
      unwired.push(who(inst));
      continue;
    }
    lines.push(`### ${who(inst)}, ${inst.manifest?.name ?? inst.type}`);
    lines.push('');
    // Dans l'ordre des broches du manifeste, puis l'ordre du fichier.
    const pinOrder = (inst.manifest?.pins ?? []).map((p) => p.name);
    const rank = (pin: string): number => {
      const i = pinOrder.indexOf(pin);
      return i < 0 ? pinOrder.length : i;
    };
    const rows = own.map(({ w, i }) => {
      const mine = w.from.startsWith(prefix) ? w.from : w.to;
      const other = mine === w.from ? w.to : w.from;
      done.add(i);
      return { pin: mine.slice(prefix.length), other, i };
    });
    rows.sort((a, b) => rank(a.pin) - rank(b.pin) || a.i - b.i);
    for (const r of rows) lines.push(`- ${r.pin} → ${end(r.other)}`);
    lines.push('');
  }

  if (unwired.length > 0) {
    lines.push(`Non câblé${unwired.length > 1 ? 's' : ''} : ${unwired.join(', ')}.`);
    lines.push('');
  }

  // Fils restants : entre deux broches de la carte, ou vers un composant intégré.
  const rest = wires.filter((_, i) => !done.has(i));
  if (rest.length > 0) {
    lines.push('## Autres fils');
    lines.push('');
    for (const w of rest) lines.push(`- ${end(w.from)} → ${end(w.to)}`);
    lines.push('');
  }
  return lines.join('\n');
}
