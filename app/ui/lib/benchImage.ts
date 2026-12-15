// app/ui/lib/benchImage.ts — Paillasse en image, SVG et PNG (phase 3, avant l'étape 11).
//
// L'image reprend ce qui est affiché dans le monde de la paillasse : carte,
// fils, vues des composants, pastilles, noms affichés et notes, en thème
// clair (lisible à l'impression), sans la sélection ni ce qui sert à éditer.
// SVG autonome, sans dépendance : chaque <svg> de premier niveau du monde est
// cloné avec ses styles calculés recopiés sur chaque élément (classes de
// Svelte et variables --pb-* résolues) ; un canvas (écran OLED, TFT) devient
// une <image> PNG ; un texte HTML (nom d'un composant, note) devient un <text>.
// Les positions viennent de la mise en page réelle, divisées par le zoom.
// Le thème clair est posé le temps de lire les styles, puis rétabli dans la
// même tâche : aucune image d'affichage ne le montre.
// PNG : le SVG dessiné dans un canvas, deux pixels par unité du tapis.

/**
 * Propriétés de présentation recopiées des styles calculés. Héritées : écrites
 * seulement si elles diffèrent du parent. Non héritées : seulement si elles
 * diffèrent de leur valeur initiale. Le SVG reste lisible et léger.
 */
const INHERITED = [
  'fill',
  'fill-opacity',
  'fill-rule',
  'stroke',
  'stroke-width',
  'stroke-opacity',
  'stroke-dasharray',
  'stroke-linecap',
  'stroke-linejoin',
  'font-family',
  'font-size',
  'font-weight',
  'font-variant-numeric',
  'text-anchor',
  'dominant-baseline',
  'letter-spacing',
  'visibility',
] as const;
const INITIAL: Record<string, string> = {
  opacity: '1',
  'stop-color': 'rgb(0, 0, 0)',
  'stop-opacity': '1',
  transform: 'none',
};

/** Éléments d'interface jamais exportés (sélection, aides de tracé, zones de clic). */
const SKIP = '.selected, .preview, .hit, .mode-label, input, .placeholder';

const NS = 'http://www.w3.org/2000/svg';

const esc = (s: string): string =>
  s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** Recopie les styles calculés de `src` (et descendants) sur `dst`, son clone. */
function inlineStyles(src: Element, dst: Element, parent: CSSStyleDeclaration | null): void {
  const cs = getComputedStyle(src);
  if (cs.display === 'none') {
    dst.remove();
    return;
  }
  const decl: string[] = [];
  for (const p of INHERITED) {
    const v = cs.getPropertyValue(p).trim();
    if (v !== '' && (parent === null || parent.getPropertyValue(p).trim() !== v)) decl.push(`${p}:${v}`);
  }
  for (const [p, initial] of Object.entries(INITIAL)) {
    const v = cs.getPropertyValue(p).trim();
    if (v !== '' && v !== initial) decl.push(`${p}:${v}`);
  }
  if (cs.transform !== 'none') {
    decl.push(`transform-origin:${cs.transformOrigin}`, `transform-box:${cs.getPropertyValue('transform-box')}`);
  }
  if (decl.length > 0) dst.setAttribute('style', decl.join(';'));
  else dst.removeAttribute('style');
  // Attributs d'interface : sans objet dans une image.
  for (const a of [...dst.attributes]) {
    if (a.name === 'class' || a.name === 'role' || a.name === 'tabindex' || a.name.startsWith('aria-') || a.name.startsWith('data-'))
      dst.removeAttribute(a.name);
  }
  const s = src.children;
  const d = [...dst.children];
  for (let i = 0; i < s.length; i += 1) {
    const a = s[i];
    const b = d[i];
    if (a && b) inlineStyles(a, b, cs);
  }
}

export interface ImageBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * SVG autonome de la paillasse. `world` : élément .world ; `zoom` : son échelle ;
 * `box` : rectangle monde à exporter (contenu et marge).
 */
export function benchSvg(world: HTMLElement, zoom: number, box: ImageBox): string {
  const html = document.documentElement;
  const theme = html.dataset.theme;
  html.dataset.theme = 'light';
  try {
    const origin = world.getBoundingClientRect();
    const at = (el: Element): [number, number, number, number] => {
      const r = el.getBoundingClientRect();
      return [(r.left - origin.left) / zoom, (r.top - origin.top) / zoom, r.width / zoom, r.height / zoom];
    };
    const parts: string[] = [];
    const bg = getComputedStyle(html).getPropertyValue('--pb-mat').trim() || '#B9CDD0';

    // Calques et vues : <svg> de premier niveau, dans l'ordre du document (empilement affiché).
    const items = [...world.querySelectorAll<Element>('svg, canvas, .note, figcaption .name')].filter(
      (el) => !el.parentElement?.closest('svg') && !el.closest(SKIP),
    );
    for (const el of items) {
      if (el instanceof HTMLCanvasElement) {
        const [x, y, w, h] = at(el);
        if (w === 0 || h === 0) continue;
        parts.push(
          `<image x="${x}" y="${y}" width="${w}" height="${h}" preserveAspectRatio="none" style="image-rendering:pixelated" href="${el.toDataURL('image/png')}"/>`,
        );
      } else if (el instanceof SVGSVGElement) {
        const [x, y] = at(el);
        // Clone exact : styles recopiés élément par élément, puis éléments d'édition retirés.
        const clone = el.cloneNode(true) as SVGSVGElement;
        const skipped = new Set(clone.querySelectorAll(SKIP));
        inlineStyles(el, clone, null);
        skipped.forEach((n) => n.remove());
        clone.setAttribute('x', String(x));
        clone.setAttribute('y', String(y));
        clone.setAttribute('overflow', 'visible');
        clone.removeAttribute('aria-label');
        clone.removeAttribute('role');
        parts.push(new XMLSerializer().serializeToString(clone));
      } else {
        // Texte HTML : nom affiché d'un composant, note (filet à gauche).
        const text = (el.textContent ?? '').trim();
        if (text === '') continue;
        const cs = getComputedStyle(el);
        const [x, y, w, h] = at(el);
        const size = parseFloat(cs.fontSize) || 12;
        const pad = parseFloat(cs.paddingLeft) || 0;
        const note = el.classList.contains('note');
        if (note) {
          parts.push(`<rect x="${x}" y="${y}" width="2" height="${h}" style="fill:${cs.borderLeftColor}"/>`);
        }
        const anchor = note ? 'start' : 'middle';
        const tx = note ? x + pad : x + w / 2;
        // Lignes d'une note longue : une ligne par tranche de hauteur de ligne.
        const lines = text.split('\n');
        lines.forEach((line, i) => {
          parts.push(
            `<text x="${tx}" y="${y + (parseFloat(cs.paddingTop) || 0) + size * 1.1 + i * (parseFloat(cs.lineHeight) || size * 1.4)}" style="font-family:${esc(cs.fontFamily)};font-size:${cs.fontSize};font-weight:${cs.fontWeight};fill:${cs.color};text-anchor:${anchor}">${esc(line)}</text>`,
          );
        });
      }
    }
    return [
      `<svg xmlns="${NS}" xmlns:xlink="http://www.w3.org/1999/xlink" width="${box.w}" height="${box.h}" viewBox="${box.x} ${box.y} ${box.w} ${box.h}">`,
      `<rect x="${box.x}" y="${box.y}" width="${box.w}" height="${box.h}" fill="${bg}"/>`,
      ...parts,
      '</svg>',
    ].join('\n');
  } finally {
    if (theme === undefined) delete html.dataset.theme;
    else html.dataset.theme = theme;
  }
}

/** Base64 d'un texte UTF-8. */
export function base64Utf8(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let bin = '';
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}

/** PNG (base64, sans préfixe) du SVG, `scale` pixels par unité du tapis. */
export async function svgToPng(svg: string, box: ImageBox, scale = 2): Promise<string> {
  // URL data: (la CSP de l'app n'autorise pas blob: pour les images).
  const img = new Image();
  img.src = `data:image/svg+xml;base64,${base64Utf8(svg)}`;
  await img.decode();
  const canvas = document.createElement('canvas');
  canvas.width = Math.round(box.w * scale);
  canvas.height = Math.round(box.h * scale);
  const g = canvas.getContext('2d');
  if (g === null) throw new Error('canvas 2D indisponible');
  g.drawImage(img, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL('image/png').slice('data:image/png;base64,'.length);
}
