import type { LegendMode } from './options';
import type { GanttRow } from './types.ts';
import {
  CANVAS_CAPACITY_CODE,
  RUST_LAYOUT,
  type RenderFailure,
} from './wasmContract';

export type CanvasFailureResolution =
  | { mode: 'svg'; svg: string }
  | { mode: 'error'; message: string };

/**
 * Reserves exactly the height the display list builds, so scrolling matches the chart.
 * A hidden legend takes no height, so the band it would occupy is left out.
 */
export function chartHeightForTaskCount(
  taskCount: number,
  legend: LegendMode = 'shown',
): number {
  if (taskCount === 0) return 0;
  return taskCount * RUST_LAYOUT.ROW_H
    + RUST_LAYOUT.HEADER_H
    + (legend === 'hidden' ? 0 : RUST_LAYOUT.LEGEND_H)
    + RUST_LAYOUT.CHART_BOTTOM_PADDING_PX;
}

/** The sizes a caller may set, in pixels; each left out is the crate's own. */
export interface RowSizes {
  rowHeight?: number;
  headerHeight?: number;
  /** The date header's scale, which decides the header's height when none is set. */
  scale?: 'week' | 'day' | 'month';
}

/**
 * The header's height as the crate draws it: `headerHeight` when set, and
 * otherwise `DAY_SCALE_HEADER_H` for the `'day'` scale, whose month, day and
 * weekday do not fit `HEADER_H`, and `HEADER_H` for the others.
 */
export function headerHeightPx(sizes: RowSizes = {}): number {
  if (sizes.headerHeight != null) return sizes.headerHeight;
  return sizes.scale === 'day' ? RUST_LAYOUT.DAY_SCALE_HEADER_H : RUST_LAYOUT.HEADER_H;
}

/**
 * `chartHeightForTaskCount` for a chart that may lay out its own rows: the
 * header, every row at its own height (or `rowHeight`), and below them the
 * legend when shown and the bottom padding. Without `rows` it is one row per
 * task, as the crate lays them out.
 */
export function chartHeightForRows(
  rows: GanttRow[] | undefined,
  taskCount: number,
  legend: LegendMode = 'shown',
  sizes: RowSizes = {},
): number {
  if (taskCount === 0) return 0;
  const rowH = sizes.rowHeight ?? RUST_LAYOUT.ROW_H;
  const rowsH = rows
    ? rows.reduce((sum, row) => sum + (row.height ?? rowH), 0)
    : taskCount * rowH;
  return rowsH
    + headerHeightPx(sizes)
    + (legend === 'hidden' ? 0 : RUST_LAYOUT.LEGEND_H)
    + RUST_LAYOUT.CHART_BOTTOM_PADDING_PX;
}

/**
 * Canvas capacity errors can use the independently bounded SVG renderer.
 * Decided by `code` alone — the message beside it is display text and is free
 * to be reworded on the Rust side.
 */
export function isCanvasCapacityError(failure: RenderFailure): boolean {
  return failure.code === CANVAS_CAPACITY_CODE;
}

/**
 * True when the SVG renderer drew a chart rather than the empty placeholder.
 *
 * `emptySvgMarkup` is passed in rather than read from `wasmContract`: at runtime
 * the only authority is `empty_svg_markup()` from the `@koyori-app/arc` build
 * actually loaded. See the note beside its call in `GanttChart.vue`.
 */
export function isRenderedSvg(svg: string, emptySvgMarkup: string): boolean {
  return svg.startsWith('<svg ') && svg !== emptySvgMarkup;
}

export function resolveCanvasFailure(
  failure: RenderFailure,
  fallbackSvg: string,
  emptySvgMarkup: string,
): CanvasFailureResolution {
  if (isCanvasCapacityError(failure) && isRenderedSvg(fallbackSvg, emptySvgMarkup)) {
    return { mode: 'svg', svg: fallbackSvg };
  }
  return { mode: 'error', message: failure.message };
}

/**
 * The width of the loading skeleton's label column, which stands in for the
 * chart's left margin, so the skeleton's bars start where the drawn chart's
 * do. It reads the bar the chart draws (`barHeight`, or `BAR_H`) the way the
 * crate's `label_width` does: with the titles shown, the title column
 * `LABEL_W` unless half the bar is wider; with them hidden, half the bar
 * (`HIDDEN_LABELS_LEFT_PX` for the default bar), and no less than
 * `HIDDEN_LABELS_MIN_LEFT_PX`. Half the bar is the room a first-day
 * milestone's diamond needs; the least is the room an edge's arrow head into a
 * task on the first day needs.
 */
export function skeletonLabelWidthPx(rowLabels?: 'shown' | 'hidden', barHeight?: number): number {
  const halfBar = (barHeight ?? RUST_LAYOUT.BAR_H) / 2;
  return rowLabels === 'hidden'
    ? Math.max(halfBar, RUST_LAYOUT.HIDDEN_LABELS_MIN_LEFT_PX)
    : Math.max(RUST_LAYOUT.LABEL_W, halfBar);
}

/**
 * The loading skeleton's bar height: the chart's bar, `barHeight` when it is
 * set and `BAR_H` otherwise, as the crate's `RowPlan` reads it. The crate
 * refuses a bar taller than a task row (`bar_height_px … is taller than a task
 * row`), and the skeleton has no error to show while it loads, so it holds the
 * bar to the row (`rowHeight`, or `ROW_H`) instead of drawing past it.
 */
export function skeletonBarHeightPx(barHeight?: number, rowHeight?: number): number {
  return Math.min(barHeight ?? RUST_LAYOUT.BAR_H, rowHeight ?? RUST_LAYOUT.ROW_H);
}
