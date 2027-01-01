/** Mirrors koyori-arc-core `CommandBuffer` JSON (serde externally-tagged `DrawOp`). */

export type ColorIdName =
  | 'BarBg'
  | 'TierLow'
  | 'TierMid'
  | 'TierHigh'
  | 'TierDone'
  | 'Dep'
  | 'Progress'
  | 'Grid'
  | 'Today'
  | 'HeaderBg'
  | 'GridLabel'
  | 'ProgressTextOnFg'
  | 'ProgressTextOnBg'
  | 'GroupRow'
  | 'Weekend'
  | 'BarStroke'
  | 'DoneBg'
  | 'DoneStroke'
  | 'WarnBg'
  | 'WarnStroke'
  | 'HardDeadline'
  | 'Note'
  | 'NoteBg'
  | 'ProgressLine'
  | 'DayNumber'
  | 'DepDone'
  | 'DepDelayed'
  | 'ColoredBarText'
  | 'ColoredBarHalo';

/**
 * A palette key: a colour name, or the `n`th colour task rows give their bars
 * (`ColorId::Row(n)`), which the chart adds after the named colours.
 */
export type PaletteKey = ColorIdName | { Row: number };

export interface CommandBuffer {
  viewport_width: number;
  viewport_height: number;
  ops: DrawOp[];
  palette: { colors: [PaletteKey, string][] };
  error?: string;
  /** Machine-readable code from `koyori-arc-core`; see `wasmContract.ts`. */
  code?: string;
}

export type DrawOp =
  | { FillRect: { x: number; y: number; w: number; h: number; color_id: number; radius: number } }
  | { StrokePath: { d: string; color_id: number; width: number } }
  | {
      StrokePolyline: {
        points: [number, number][];
        color_id: number;
        width: number;
        dash: string | null;
      };
    }
  | { FillPolygon: { points: [number, number][]; color_id: number } }
  | {
      DrawText: {
        x: number;
        y: number;
        text: string;
        color_id: number;
        anchor: number;
        size: number;
        weight: number;
      };
    }
  | { GroupStart: { task_id: string | null } }
  | 'GroupEnd'
  | { StrokeDashedPath: { d: string; color_id: number; width: number; dash: string } }
  | {
      FillRectAlpha: {
        x: number;
        y: number;
        w: number;
        h: number;
        color_id: number;
        radius: number;
        alpha: number;
      };
    }
  | {
      StrokePathAlpha: {
        d: string;
        color_id: number;
        width: number;
        alpha: number;
        dash: string | null;
      };
    }
  | {
      DrawHaloText: {
        x: number;
        y: number;
        text: string;
        color_id: number;
        anchor: number;
        size: number;
        weight: number;
        halo_color_id: number;
        halo_width: number;
      };
    }
  | {
      FillStrokePolygon: {
        points: [number, number][];
        color_id: number;
        stroke_color_id: number;
        stroke_width: number;
      };
    };

export interface TaskHitRegion {
  taskId: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface ReplayResult {
  hitRegions: TaskHitRegion[];
}

/** u8 tags from `canvas.rs::color_id_tag` — must stay in sync with Rust. */
const COLOR_ID_NAMES: ColorIdName[] = [
  'BarBg',
  'TierLow',
  'TierMid',
  'TierHigh',
  'TierDone',
  'Dep',
  'Progress',
  'Grid',
  'Today',
  'HeaderBg',
  'GridLabel',
  'ProgressTextOnFg',
  'ProgressTextOnBg',
  'GroupRow',
  'Weekend',
  'BarStroke',
  'DoneBg',
  'DoneStroke',
  'WarnBg',
  'WarnStroke',
  'HardDeadline',
  'Note',
  'NoteBg',
  'ProgressLine',
  'DayNumber',
  'DepDone',
  'DepDelayed',
  'ColoredBarText',
  'ColoredBarHalo',
];

/** The tag of `ColorId::Row(0)`; `Row(n)` is this plus `n`. */
const ROW_COLOR_TAG_BASE = 256;

/**
 * Where a colour the palette has no entry for falls back to — the same table
 * as `ColorId::fallback` in the crate. Names added after the standard palette
 * was pinned are left out of it until a caller sets them.
 */
const COLOR_FALLBACK: Partial<Record<ColorIdName, ColorIdName>> = {
  GroupRow: 'HeaderBg',
  Weekend: 'HeaderBg',
  BarStroke: 'GridLabel',
  DoneBg: 'BarBg',
  DoneStroke: 'GridLabel',
  WarnBg: 'BarBg',
  WarnStroke: 'Progress',
  HardDeadline: 'Progress',
  Note: 'GridLabel',
  NoteBg: 'HeaderBg',
  ProgressLine: 'Progress',
  DepDone: 'Dep',
  DepDelayed: 'Dep',
  ColoredBarText: 'ProgressTextOnBg',
  ColoredBarHalo: 'ProgressTextOnFg',
};

function paletteColor(buffer: CommandBuffer, name: ColorIdName): string | undefined {
  const entry = buffer.palette.colors.find(([id]) => id === name);
  if (entry) return entry[1];
  const fallback = COLOR_FALLBACK[name];
  return fallback ? paletteColor(buffer, fallback) : undefined;
}

/**
 * A canvas cannot draw `var(--name)`, which the SVG path writes as it is. It is
 * read off the canvas element's computed style, where the caller's tokens are
 * in scope; a name with no value there draws black, as a missing colour does.
 */
export function resolveCssColor(color: string, el: Element | undefined): string {
  const match = /^var\((--[A-Za-z0-9_-]+)\)$/.exec(color);
  if (!match) return color;
  if (!el || typeof getComputedStyle === 'undefined') return '#000000';
  return getComputedStyle(el).getPropertyValue(match[1]).trim() || '#000000';
}

function resolveColor(buffer: CommandBuffer, colorId: number, el?: Element): string {
  if (colorId === 255) return '#374151';
  if (colorId >= ROW_COLOR_TAG_BASE) {
    const n = colorId - ROW_COLOR_TAG_BASE;
    const entry = buffer.palette.colors.find(
      ([id]) => typeof id === 'object' && id !== null && id.Row === n,
    );
    return resolveCssColor(entry?.[1] ?? '#000000', el);
  }
  const name = COLOR_ID_NAMES[colorId];
  if (!name) return '#000000';
  return resolveCssColor(paletteColor(buffer, name) ?? '#000000', el);
}

function unionRect(
  r: { x: number; y: number; w: number; h: number },
  x: number,
  y: number,
  w: number,
  h: number,
) {
  if (w <= 0 || h <= 0) return r;
  const x2 = x + w;
  const y2 = y + h;
  if (r.w === 0 && r.h === 0) return { x, y, w, h };
  const nx = Math.min(r.x, x);
  const ny = Math.min(r.y, y);
  const nx2 = Math.max(r.x + r.w, x2);
  const ny2 = Math.max(r.y + r.h, y2);
  return { x: nx, y: ny, w: nx2 - nx, h: ny2 - ny };
}

function fillRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
) {
  if (radius > 0 && typeof ctx.roundRect === 'function') {
    ctx.beginPath();
    ctx.roundRect(x, y, w, h, radius);
    ctx.fill();
    return;
  }
  ctx.fillRect(x, y, w, h);
}

function applyStrokeStyle(
  ctx: CanvasRenderingContext2D,
  buffer: CommandBuffer,
  colorId: number,
  width: number,
  dash: string | null,
) {
  ctx.strokeStyle = resolveColor(buffer, colorId, ctx.canvas);
  ctx.lineWidth = width;
  if (dash) {
    const parts = dash.split(',').map((s) => Number.parseFloat(s.trim()));
    ctx.setLineDash(parts.every(Number.isFinite) ? parts : []);
  } else {
    ctx.setLineDash([]);
  }
}

/**
 * Replay a wasm-produced `CommandBuffer` onto a Canvas2D context.
 * Single JS loop — no per-op wasm round-trips.
 */
export function replayCommands(
  ctx: CanvasRenderingContext2D,
  buffer: CommandBuffer,
): ReplayResult {
  const hitRegions: TaskHitRegion[] = [];
  let currentTaskId: string | null = null;
  let groupBounds = { x: 0, y: 0, w: 0, h: 0 };

  ctx.clearRect(0, 0, buffer.viewport_width, buffer.viewport_height);

  for (const op of buffer.ops) {
    if (op === 'GroupEnd') {
      if (currentTaskId && groupBounds.w > 0 && groupBounds.h > 0) {
        hitRegions.push({
          taskId: currentTaskId,
          x: groupBounds.x,
          y: groupBounds.y,
          w: groupBounds.w,
          h: groupBounds.h,
        });
      }
      currentTaskId = null;
      groupBounds = { x: 0, y: 0, w: 0, h: 0 };
      continue;
    }

    if ('GroupStart' in op) {
      currentTaskId = op.GroupStart.task_id;
      groupBounds = { x: 0, y: 0, w: 0, h: 0 };
      continue;
    }

    if ('FillRect' in op) {
      const { x, y, w, h, color_id, radius } = op.FillRect;
      ctx.fillStyle = resolveColor(buffer, color_id, ctx.canvas);
      fillRoundedRect(ctx, x, y, w, h, radius);
      if (currentTaskId) {
        groupBounds = unionRect(groupBounds, x, y, w, h);
      }
      continue;
    }

    if ('FillRectAlpha' in op) {
      const { x, y, w, h, color_id, radius, alpha } = op.FillRectAlpha;
      ctx.fillStyle = resolveColor(buffer, color_id, ctx.canvas);
      const before = ctx.globalAlpha;
      ctx.globalAlpha = before * alpha;
      fillRoundedRect(ctx, x, y, w, h, radius);
      ctx.globalAlpha = before;
      if (currentTaskId) {
        groupBounds = unionRect(groupBounds, x, y, w, h);
      }
      continue;
    }

    if ('FillPolygon' in op || 'FillStrokePolygon' in op) {
      // `FillStrokePolygon` strokes its outline over the fill, as SVG draws a
      // polygon with a stroke.
      const { points, color_id } = 'FillPolygon' in op ? op.FillPolygon : op.FillStrokePolygon;
      if (points.length === 0) continue;
      ctx.fillStyle = resolveColor(buffer, color_id, ctx.canvas);
      ctx.beginPath();
      ctx.moveTo(points[0][0], points[0][1]);
      for (let i = 1; i < points.length; i++) {
        ctx.lineTo(points[i][0], points[i][1]);
      }
      ctx.closePath();
      ctx.fill();
      if ('FillStrokePolygon' in op) {
        const { stroke_color_id, stroke_width } = op.FillStrokePolygon;
        applyStrokeStyle(ctx, buffer, stroke_color_id, stroke_width, null);
        ctx.stroke();
      }
      if (currentTaskId && points.length > 0) {
        const xs = points.map((p) => p[0]);
        const ys = points.map((p) => p[1]);
        const minX = Math.min(...xs);
        const minY = Math.min(...ys);
        groupBounds = unionRect(
          groupBounds,
          minX,
          minY,
          Math.max(...xs) - minX,
          Math.max(...ys) - minY,
        );
      }
      continue;
    }

    if ('StrokePath' in op) {
      const { d, color_id, width } = op.StrokePath;
      applyStrokeStyle(ctx, buffer, color_id, width, null);
      const path = new Path2D(d);
      ctx.stroke(path);
      continue;
    }

    if ('StrokePathAlpha' in op) {
      const { d, color_id, width, alpha, dash } = op.StrokePathAlpha;
      applyStrokeStyle(ctx, buffer, color_id, width, dash);
      const before = ctx.globalAlpha;
      ctx.globalAlpha = before * alpha;
      ctx.stroke(new Path2D(d));
      ctx.globalAlpha = before;
      ctx.setLineDash([]);
      continue;
    }

    if ('StrokeDashedPath' in op) {
      const { d, color_id, width, dash } = op.StrokeDashedPath;
      applyStrokeStyle(ctx, buffer, color_id, width, dash);
      ctx.stroke(new Path2D(d));
      ctx.setLineDash([]);
      continue;
    }

    if ('StrokePolyline' in op) {
      const { points, color_id, width, dash } = op.StrokePolyline;
      if (points.length < 2) continue;
      applyStrokeStyle(ctx, buffer, color_id, width, dash);
      ctx.beginPath();
      ctx.moveTo(points[0][0], points[0][1]);
      for (let i = 1; i < points.length; i++) {
        ctx.lineTo(points[i][0], points[i][1]);
      }
      ctx.stroke();
      continue;
    }

    if ('DrawText' in op) {
      const { x, y, text, color_id, anchor, size, weight } = op.DrawText;
      ctx.fillStyle = resolveColor(buffer, color_id, ctx.canvas);
      setTextStyle(ctx, anchor, size, weight);
      ctx.fillText(text, x, y);
      ctx.textAlign = 'start';
      continue;
    }

    if ('DrawHaloText' in op) {
      const { x, y, text, color_id, anchor, size, weight, halo_color_id, halo_width } =
        op.DrawHaloText;
      setTextStyle(ctx, anchor, size, weight);
      // The band first, round the glyphs, then the glyphs over it: what SVG's
      // `paint-order="stroke"` draws.
      ctx.strokeStyle = resolveColor(buffer, halo_color_id, ctx.canvas);
      ctx.lineWidth = halo_width;
      ctx.lineJoin = 'round';
      ctx.setLineDash([]);
      ctx.strokeText(text, x, y);
      ctx.lineJoin = 'miter';
      ctx.fillStyle = resolveColor(buffer, color_id, ctx.canvas);
      ctx.fillText(text, x, y);
      ctx.textAlign = 'start';
    }
  }

  return { hitRegions };
}

function setTextStyle(
  ctx: CanvasRenderingContext2D,
  anchor: number,
  size: number,
  weight: number,
): void {
  ctx.font = `${weight} ${size}px sans-serif`;
  ctx.textBaseline = 'alphabetic';
  if (anchor === 1) ctx.textAlign = 'center';
  else if (anchor === 2) ctx.textAlign = 'end';
  else ctx.textAlign = 'start';
}

export function parseCommandBuffer(json: string): CommandBuffer {
  try {
    return JSON.parse(json) as CommandBuffer;
  } catch {
    // No `code`: this failure happened in transit, not in Rust, so it must not
    // be mistaken for a capacity error that has an SVG fallback.
    return {
      viewport_width: 0,
      viewport_height: 0,
      ops: [],
      palette: { colors: [] },
      error: 'invalid json',
    };
  }
}

export function findTaskAtPoint(
  hitRegions: TaskHitRegion[],
  x: number,
  y: number,
): string | null {
  for (let i = hitRegions.length - 1; i >= 0; i--) {
    const r = hitRegions[i];
    if (x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h) {
      return r.taskId;
    }
  }
  return null;
}
