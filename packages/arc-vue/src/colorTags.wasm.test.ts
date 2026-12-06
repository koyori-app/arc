/**
 * @vitest-environment happy-dom
 *
 * The canvas path and the SVG path paint the same colours. Every colour name
 * gets a colour of its own and two task rows give their bars colours, so a
 * colour number the canvas reads off the wrong palette entry paints a colour
 * the SVG does not.
 *
 * Needs `scripts/build-npm.sh` to have produced `crates/koyori-arc-core/pkg`.
 */
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import init, { render_canvas_commands, render_svg } from '@koyori-app/arc';
import { buildOptionsJson, type PaletteOverrides } from './options';
import { parseCommandBuffer, replayCommands, type ColorIdName } from './replayCommands';
import type { GanttDep, GanttRow, GanttTask } from './types.ts';

const NAMES: ColorIdName[] = [
  'BarBg', 'TierLow', 'TierMid', 'TierHigh', 'TierDone', 'Dep', 'Progress', 'Grid', 'Today',
  'HeaderBg', 'GridLabel', 'ProgressTextOnFg', 'ProgressTextOnBg', 'GroupRow', 'Weekend',
  'BarStroke', 'DoneBg', 'DoneStroke', 'WarnBg', 'WarnStroke', 'HardDeadline', 'Note', 'NoteBg',
  'ProgressLine', 'DayNumber', 'DepDone', 'DepDelayed', 'ColoredBarText', 'ColoredBarHalo',
];
// #0000NN: a distinct colour per name, none equal to a row colour below.
const palette = Object.fromEntries(
  NAMES.map((name, i) => [name, `#0000${(i + 1).toString(16).padStart(2, '0')}`]),
) as PaletteOverrides;

const tasks: GanttTask[] = [
  { id: 'a', title: 'A', progress_pct: 50, start: '2026-11-02', end: '2026-11-06' },
  { id: 'b', title: 'B', progress_pct: 60, start: '2026-11-05', end: '2026-11-10' },
  { id: 'c', title: 'C', progress_pct: 10, start: '2026-11-03', end: '2026-11-09' },
  { id: 'd', title: 'D', progress_pct: 0, start: '2026-11-04', end: '2026-11-08' },
];
const rows: GanttRow[] = [
  { kind: 'group' },
  { kind: 'task', task_id: 'a', color: '#ff0001', state: 'warn', note: 'late' },
  { kind: 'task', task_id: 'b', color: '#ff0002', state: 'done' },
  { kind: 'task', task_id: 'c', color: '#ff0001' },
  { kind: 'task', task_id: 'd', state: 'normal', hard_deadline: '2026-11-12' },
];
const deps: GanttDep[] = [
  { blocker_task_id: 'a', blocked_task_id: 'b', state: 'delayed' },
  { blocker_task_id: 'c', blocked_task_id: 'd', state: 'done' },
];

beforeAll(async () => {
  // happy-dom has no Path2D; the replay only hands it to the recording context.
  vi.stubGlobal('Path2D', class {});
  const pkgDir = dirname(createRequire(import.meta.url).resolve('@koyori-app/arc/package.json'));
  await init({ module_or_path: readFileSync(join(pkgDir, 'koyori_arc_core_bg.wasm')) });
});

/**
 * The colour of each paint in drawing order, as `fill:#…` / `stroke:#…`. The
 * SVG writes elements in the display list's order, as the canvas replays its
 * ops. A text with no colour of its own is left out of both (the SVG lets it
 * inherit; the canvas paints it #374151). A polygon's outline is left out: the
 * canvas fills polygons only.
 */
function svgPaints(svg: string): string[] {
  const out: string[] = [];
  const body = svg.replace(/<title>[^<]*<\/title>/g, '');
  for (const m of body.matchAll(/<(rect|path|line|polyline|polygon|text)\b([^>]*)>/g)) {
    const [, tag, attrs] = m;
    const attr = (name: string) => new RegExp(`\\b${name}="(#[0-9a-f]{6})"`).exec(attrs)?.[1];
    const fill = attr('fill');
    const stroke = attr('stroke');
    if (tag === 'rect' || tag === 'polygon') {
      if (fill) out.push(`fill:${fill}`);
    } else if (tag === 'text') {
      if (stroke) out.push(`stroke:${stroke}`);
      if (fill) out.push(`fill:${fill}`);
    } else if (stroke) {
      out.push(`stroke:${stroke}`);
    }
  }
  return out;
}

function canvasPaints(json: string): string[] {
  const out: string[] = [];
  const style: Record<string, unknown> = {};
  const canvas = document.createElement('canvas');
  const paint = (kind: 'fill' | 'stroke') => {
    const value = String(style[kind === 'fill' ? 'fillStyle' : 'strokeStyle']);
    if (value !== '#374151') out.push(`${kind}:${value}`);
  };
  const ctx = new Proxy(style, {
    get: (_t, key) => {
      if (key === 'canvas') return canvas;
      if (key === 'fill' || key === 'fillRect' || key === 'fillText') return () => paint('fill');
      if (key === 'stroke' || key === 'strokeText') return () => paint('stroke');
      if (typeof key === 'string' && key in style) return style[key];
      return () => {};
    },
    set: (_t, key, value) => {
      style[key as string] = value;
      return true;
    },
  }) as unknown as CanvasRenderingContext2D;
  replayCommands(ctx, parseCommandBuffer(json));
  return out;
}

describe('colour numbers on the canvas path', () => {
  for (const rowColorProgress of ['shade', 'line'] as const) {
    it(`paint the colours the SVG paints (${rowColorProgress})`, () => {
      const options = buildOptionsJson({
        palette,
        rowColorProgress,
        today: '2026-11-06',
        weekendDays: [5, 6],
        scale: 'day',
        progressLine: 'by_row',
      });
      const tasksJson = JSON.stringify(tasks);
      const depsJson = JSON.stringify(deps);
      const rowsJson = JSON.stringify(rows);
      const svg = svgPaints(render_svg(tasksJson, depsJson, options, rowsJson));
      const canvas = canvasPaints(render_canvas_commands(tasksJson, depsJson, options, rowsJson));
      expect(svg).toContain('fill:#ff0001');
      expect(svg).toContain('fill:#ff0002');
      // The halo's band and its glyphs, in that order.
      expect(svg.join(' ')).toContain('stroke:#00001d fill:#00001c');
      expect(canvas).toEqual(svg);
    });
  }
});
