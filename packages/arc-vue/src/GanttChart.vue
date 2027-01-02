<script setup lang="ts">
import { ref, computed, onMounted, onBeforeUnmount, watch, nextTick, getCurrentInstance } from 'vue';
import init, {
  render_svg,
  render_svg_error,
  render_canvas_commands,
  empty_svg_markup,
} from '@koyori-app/arc';
import type { GanttTask, GanttDep, GanttRow } from './types.ts';
import {
  parseCommandBuffer,
  replayCommands,
  findTaskAtPoint,
  type TaskHitRegion,
} from './replayCommands';
import { resetCanvasElement } from './canvasLifecycle';
import {
  buildOptionsJson,
  type DepEmphasis,
  type DepFilter,
  type PaletteOverrides,
  type ProgressLineMode,
  type RowColorPercent,
  type RowColorProgress,
  type ViewRange,
} from './options';
import { backingSize, cssPointFromClient } from './canvasScale';
import {
  chartHeightForRows,
  isCanvasCapacityError,
  resolveCanvasFailure,
  skeletonBarHeightPx,
  skeletonLabelWidthPx,
} from './canvasFallback';
import {
  EMPTY_SVG_MARKUP,
  RUST_LAYOUT,
  parseRenderError,
  type RenderFailure,
} from './wasmContract';

/**
 * The loading skeleton mimics a real chart row, so its metrics are the crate's.
 * `v-bind` in `<style>` is what keeps them from being retyped as CSS literals:
 * these are the same numbers `wasmContract.test.ts` pins to
 * `display_list/constants.rs`, not a second set that happens to match today.
 */
const skeletonRowH = computed(() => `${props.rowHeight ?? RUST_LAYOUT.ROW_H}px`);
// A chart without the title column has no label slot in its skeleton either,
// only the left margin the chart keeps for a first-day milestone. This width
// is the one the tests pin, so it is set inline on the skeleton as a custom
// property instead of through `v-bind` in `<style>`: the Node build of Vue
// that the tests load makes `useCssVars` a no-op, and a value the tests
// cannot read is a value they cannot pin (GanttChart.skeleton.test.ts).
const skeletonLabelW = computed(
  () => `${skeletonLabelWidthPx(props.rowLabels, props.barHeight)}px`,
);
// The skeleton's bar is the chart's bar (`barHeight`, held to the row as the
// crate holds it), set inline for the same reason as the label width.
const skeletonBarH = computed(
  () => `${skeletonBarHeightPx(props.barHeight, props.rowHeight)}px`,
);

const props = defineProps<{
  tasks: GanttTask[];
  deps?: GanttDep[];
  today?: string; // ISO 8601 date ("2026-06-16") or date-time ("2026-06-16T09:00:00+09:00")
  /**
   * The viewer's time zone as minutes east of UTC (JST is 540). Date-time
   * strings that carry an offset (`start`, `end`, `today`) are converted to this
   * zone's calendar day; date-only strings never are. Left out, the day as
   * written is used. It is never read from the browser: the caller says it, so
   * the same data draws the same days for every viewer (see SPEC.md).
   */
  tzOffsetMinutes?: number;
  /**
   * `'hidden'` leaves the colour legend out and takes its height off the
   * chart, for a caller that draws its own (see `loadLegendSpec`). Left out,
   * the legend is drawn as before. It is a string and not a boolean on purpose:
   * Vue turns an omitted boolean prop into `false`, which here would hide the
   * legend of every existing caller.
   */
  legend?: 'shown' | 'hidden';
  /**
   * `'hidden'` leaves the title column out: the days start half a bar
   * (`HIDDEN_LABELS_LEFT_PX`, or half of `barHeight` when it is set, and no
   * less than `HIDDEN_LABELS_MIN_LEFT_PX`) in from the left edge, and a click hits only the bars and the milestones' diamonds.
   * For a caller that lays the chart beside a list of its own. A string for the
   * same reason as `legend`.
   */
  rowLabels?: 'shown' | 'hidden';
  /** `'hidden'` leaves out the `NN%` on every bar and milestone. */
  percentLabels?: 'shown' | 'hidden';
  /**
   * The chart's rows, top to bottom, for a caller that lays them out itself
   * beside a list of its own: task rows and group rows (a band, no bar). A
   * task left out is not drawn. Left out, one row per task as the crate lays
   * them out. See `docs/design/external-rows.md`.
   */
  rows?: GanttRow[];
  /** Height of a row in pixels. Left out, the crate's own. */
  rowHeight?: number;
  /** Height of the date header in pixels. Left out, the crate's own. */
  headerHeight?: number;
  /** Height of a bar in pixels. Left out, the crate's own. */
  barHeight?: number;
  /** `'bottom'` sets a bar low in a tall row, leaving the room above it. */
  barAlign?: 'middle' | 'bottom';
  /**
   * Colours that replace the chart's own, by colour name, such as
   * `{ HeaderBg: 'var(--koyori-color-surface)' }`. The SVG path writes
   * `var(--…)` as it is, and the browser follows a token whenever it changes.
   * The canvas path reads it off the canvas's computed style when it paints,
   * and paints again when the colour scheme or an ancestor's `class`, `style`
   * or `data-*` changes. A token changed any other way (a stylesheet swapped
   * in, say) needs `repaint()`, or the palette passed again as a new object.
   */
  palette?: PaletteOverrides;
  /** Width of a day in pixels. Left out, the crate's own. */
  pxPerDay?: number;
  /**
   * What the date header marks: `'week'` (the default), `'day'` (every day's
   * number and weekday, and the month above the first day of each), or
   * `'month'`. With `'day'` and no `headerHeight`, the header is 48 px, room
   * for its three tiers. A `headerHeight` below 48 leaves the months out rather
   * than draw them over the days.
   */
  scale?: 'week' | 'day' | 'month';
  /** Weekday numbers drawn as weekend bands, 0 for Monday to 6 for Sunday. */
  weekendDays?: number[];
  /** Seven labels, Monday first, for the `'day'` scale, such as `['月', …, '日']`. */
  weekdayLabels?: string[];
  /** The days the chart shows, both included; left out, every task's days. */
  view?: ViewRange;
  /** How the progress line is drawn; left out, the line as before. */
  progressLine?: ProgressLineMode;
  /**
   * How a bar whose row gives a `color` shows its progress: `'shade'` (the
   * default) the colour over the progress and faint over the rest, `'line'`
   * the whole bar in the colour and the progress as a line under it.
   */
  rowColorProgress?: RowColorProgress;
  /**
   * How a bar whose row gives a `color` shows its percent label: `'halo'` (the
   * default) inside the bar over a band of `ColoredBarHalo` (palette names
   * `ColoredBarText` and `ColoredBarHalo`), `'hidden'` not at all.
   */
  rowColorPercent?: RowColorPercent;
  /**
   * The task whose dependency edges are drawn strong, the others faint. Left
   * out, or an id the chart does not have, draws every edge alike. The chart
   * does not set it itself: pass the task the caller has selected, for
   * instance from `taskClick`.
   */
  highlightTaskId?: string | null;
  /**
   * How the dependency edges are weighted while no task is highlighted:
   * `'flat'` (the default) alike, `'tiered'` the delayed edges dark and thick
   * and the other open ones faint and thin.
   */
  depEmphasis?: DepEmphasis | null;
  /**
   * Which dependency edges are drawn: `'all'` (the default), `'delayed'`, or
   * `'selected'` (the `highlightTaskId` task's only).
   */
  depFilter?: DepFilter | null;
  /** Render backend — default `svg` preserves existing DOM projection. */
  backend?: 'svg' | 'canvas';
  /** Override auto-detected device tier (VRT / Storybook should pin this). */
  deviceTier?: 'low' | 'high';
  /**
   * The caller's scroll area the chart sits in (an element, or `window`), for a
   * chart that scrolls together with something beside it, such as the caller's
   * own task list. Given, the chart keeps no scroll area of its own: it is as
   * tall as its rows, the caller's area scrolls it, and on a low-tier device the
   * rows it draws are the ones inside that area's view. Left out, a low-tier
   * chart scrolls inside its own area of at most `min(70vh, 600px)`, as before.
   */
  scrollContainer?: HTMLElement | Window | null;
  /**
   * The `taskClick` listener, passed as `@task-click` as before: a click on a
   * task's bar calls it with the task. Only while one listens does a bar show the
   * pointer cursor.
   *
   * `taskClick` is received as a prop and not declared with `defineEmits`: Vue
   * leaves the listener of a declared event out of deciding whether the chart
   * updates, so a parent switching `:onTaskClick="on ? handle : undefined"`
   * would leave the cursor as it was.
   */
  onTaskClick?: TaskClickListener | TaskClickListener[];
  /** The `taskClick` listener given as `@task-click.once`: called for the first click only. */
  onTaskClickOnce?: TaskClickListener | TaskClickListener[];
}>();

type TaskClickListener = (task: GanttTask) => void;

const instance = getCurrentInstance();

function hasListener(listener: TaskClickListener | TaskClickListener[] | undefined): boolean {
  return Array.isArray(listener) ? listener.length > 0 : !!listener;
}

/**
 * A `.once` listener has been called. Vue's `emit` calls it once per component
 * and then never again, even if the parent passes it, or another one, again.
 */
const onceCalled = ref(false);

/** A bar can be clicked: someone listens to `taskClick`. Only then does a bar show the pointer cursor. */
const clickable = computed(
  () => hasListener(props.onTaskClick) || (hasListener(props.onTaskClickOnce) && !onceCalled.value),
);

/** Calls the `taskClick` listeners through Vue's `emit`, which also keeps `.once` to one call. */
function emitTaskClick(task: GanttTask) {
  instance?.emit('taskClick', task);
  if (hasListener(props.onTaskClickOnce)) onceCalled.value = true;
}
/** The canvas path: the pointer is over a task's hit region (the SVG path uses CSS instead). */
const pointerOverTask = ref(false);
/** A hover hit test is waiting for the next frame (kept apart from its id, which may be set after it ran). */
let hoverPending = false;
let hoverFrameId = 0;
let hoverPoint: { clientX: number; clientY: number } | null = null;

const ready = ref(false);
const svg = ref('');
const scrollY = ref(0);
const clientHeight = ref(600);
const scrollRef = ref<HTMLElement | null>(null);
const canvasRef = ref<HTMLCanvasElement | null>(null);
const hitRegions = ref<TaskHitRegion[]>([]);
const canvasFallbackSvg = ref('');
const canvasError = ref('');
const canvasFailure = ref<RenderFailure | null>(null);
/** 描いた canvas の CSS の寸法。当たり判定はこの座標で押した点を照らす。 */
let canvasCssSize = { width: 0, height: 0 };
/**
 * The empty-chart markup of the `@koyori-app/arc` build actually loaded.
 *
 * Two checks that look redundant answer different questions, so keep both:
 * - `EMPTY_SVG_MARKUP` in `wasmContract.ts` is checked against the Rust source
 *   by `wasmContract.test.ts`. That catches drift *inside this repo*, at build
 *   time, without needing a Wasm build.
 * - This ref is what every *runtime* comparison uses. `arc-vue` and
 *   `@koyori-app/arc` ship as separate packages and can be installed at
 *   different versions, and no test in this repo can see that pairing. Asking
 *   the loaded module is the only way to be right about it.
 *
 * Deleting either one because "it is already covered" reopens one of the two.
 */
const emptySvgMarkup = ref(EMPTY_SVG_MARKUP);

const useCanvas = computed(() => props.backend === 'canvas');

const outerScroll = computed(() => props.scrollContainer ?? null);

/**
 * The window of rows to draw, in the chart's own y: from the top of the
 * caller's view (or the chart's top, whichever is lower) for the height of that
 * view. A chart below the view's top starts at its own top; the rows past the
 * view's bottom are drawn too, which costs a few rows and never leaves a gap.
 */
function outerViewport(container: HTMLElement | Window, chart: HTMLElement) {
  const chartTop = chart.getBoundingClientRect().top;
  const isWindow = typeof window !== 'undefined' && container === window;
  const viewTop = isWindow ? 0 : (container as HTMLElement).getBoundingClientRect().top + (container as HTMLElement).clientTop;
  const viewHeight = isWindow ? window.innerHeight : (container as HTMLElement).clientHeight;
  return { scrollY: Math.max(0, viewTop - chartTop), clientHeight: viewHeight };
}

function syncScrollViewport(el?: HTMLElement | null) {
  const container = outerScroll.value;
  if (container) {
    if (!scrollRef.value) return;
    const view = outerViewport(container, scrollRef.value);
    scrollY.value = view.scrollY;
    clientHeight.value = view.clientHeight;
    return;
  }
  const scrollEl = el ?? scrollRef.value;
  if (!scrollEl) return;
  scrollY.value = scrollEl.scrollTop;
  clientHeight.value = scrollEl.clientHeight;
}

// The caller's area scrolls the chart, so its scroll re-reads the window, once
// a frame, and so does a change of the view's size: the window's resize for the
// window, and a ResizeObserver for an element, whose size can change with the
// window still (a split pane widened, say).
let outerFrame = 0;
let outerResize: ResizeObserver | null = null;
function scheduleOuterSync() {
  if (outerFrame) return;
  const run = () => {
    outerFrame = 0;
    syncScrollViewport();
  };
  if (typeof requestAnimationFrame === 'function') outerFrame = requestAnimationFrame(run);
  else run();
}
function detachOuter(container: HTMLElement | Window | null) {
  container?.removeEventListener('scroll', scheduleOuterSync);
  if (container && typeof window !== 'undefined') {
    window.removeEventListener('resize', scheduleOuterSync);
  }
  outerResize?.disconnect();
  outerResize = null;
}
watch(
  outerScroll,
  (container, previous) => {
    detachOuter(previous ?? null);
    if (!container) return;
    container.addEventListener('scroll', scheduleOuterSync, { passive: true });
    if (typeof window !== 'undefined') {
      window.addEventListener('resize', scheduleOuterSync, { passive: true });
    }
    // Without a ResizeObserver (server rendering, an old browser), the window's
    // resize is all there is to go on.
    if (!(typeof window !== 'undefined' && container === window) && typeof ResizeObserver !== 'undefined') {
      outerResize = new ResizeObserver(scheduleOuterSync);
      outerResize.observe(container as HTMLElement);
    }
    scheduleOuterSync();
  },
  { immediate: true },
);
onBeforeUnmount(() => {
  detachOuter(outerScroll.value);
  if (outerFrame && typeof cancelAnimationFrame === 'function') cancelAnimationFrame(outerFrame);
  outerFrame = 0;
});

onMounted(async () => {
  await init();
  // Read once, before `ready` unblocks the computeds that compare against it.
  emptySvgMarkup.value = empty_svg_markup();
  ready.value = true;
  await nextTick();
  syncScrollViewport();
  if (requestedVirtualization.value) {
    viewportReady.value = true;
  }
});

function detectDeviceTier(): 'low' | 'high' {
  if (props.deviceTier) return props.deviceTier;
  if (typeof navigator === 'undefined') return 'low';
  const nav = navigator as Navigator & { deviceMemory?: number };
  if (nav.deviceMemory === undefined) return 'low';
  if (nav.deviceMemory <= 4) return 'low';
  if (navigator.hardwareConcurrency <= 4) return 'low';
  return 'high';
}

const deviceTier = computed(() => detectDeviceTier());
/** CSS class: requested virtualization state (does not wait for DOM measure). */
const requestedVirtualization = computed(() => deviceTier.value === 'low');
/** WASM viewport: only after DOM reflects CSS and scroll metrics are synced. */
const viewportReady = ref(false);

watch(requestedVirtualization, async (virtual) => {
  if (!virtual) {
    viewportReady.value = false;
    return;
  }
  viewportReady.value = false;
  await nextTick();
  syncScrollViewport();
  viewportReady.value = true;
}, { flush: 'post' });

const chartHeight = computed(() => {
  if (displayError.value) return 0;
  return chartHeightForRows(props.rows, props.tasks.length, props.legend, {
    rowHeight: props.rowHeight,
    headerHeight: props.headerHeight,
    scale: props.scale,
  });
});

const scrollViewport = computed(() => {
  if (!requestedVirtualization.value || !viewportReady.value) return undefined;
  return {
    scroll_y: scrollY.value,
    client_height: clientHeight.value,
  };
});

/** Every option but the scroll window, which the two paths set differently. */
function chartOptionsJson(scroll: { scroll_y: number; client_height: number } | undefined) {
  return buildOptionsJson({
    today: props.today,
    scrollViewport: scroll,
    tzOffsetMinutes: props.tzOffsetMinutes,
    legend: props.legend,
    rowLabels: props.rowLabels,
    percentLabels: props.percentLabels,
    rowHeightPx: props.rowHeight,
    headerHeightPx: props.headerHeight,
    barHeightPx: props.barHeight,
    barAlign: props.barAlign,
    palette: props.palette,
    pxPerDay: props.pxPerDay,
    scale: props.scale,
    weekendDays: props.weekendDays,
    weekdayLabels: props.weekdayLabels,
    view: props.view,
    progressLine: props.progressLine,
    rowColorProgress: props.rowColorProgress,
    rowColorPercent: props.rowColorPercent,
    highlightTaskId: props.highlightTaskId,
    depEmphasis: props.depEmphasis,
    depFilter: props.depFilter,
  });
}

const optionsJson = computed(() => chartOptionsJson(scrollViewport.value));

/**
 * The trailing `rows_json` argument, passed only when the caller lays out the
 * rows. Left out, the entry points are called with the three arguments they
 * took before rows existed.
 */
const rowsArgs = computed<[] | [string]>(() =>
  props.rows ? [JSON.stringify(props.rows)] : [],
);

/**
 * Single chokepoint for both WASM entry points: while virtualization is
 * requested but the viewport is not yet measured (initial mount, tier-flip
 * window), defer the render instead of issuing a full-range WASM call.
 * Non-virtual (high tier) renders are never delayed.
 */
const viewportPending = computed(
  () => requestedVirtualization.value && !viewportReady.value,
);

const svgHtml = computed<string | null>(() => {
  if (!ready.value || props.tasks.length === 0 || useCanvas.value) return '';
  if (viewportPending.value) return null;
  return render_svg(
    JSON.stringify(props.tasks),
    JSON.stringify(props.deps ?? []),
    optionsJson.value,
    ...rowsArgs.value,
  );
});

const canvasCommandsJson = computed(() => {
  if (!ready.value || props.tasks.length === 0 || !useCanvas.value) return '';
  if (viewportPending.value) return '';
  return render_canvas_commands(
    JSON.stringify(props.tasks),
    JSON.stringify(props.deps ?? []),
    optionsJson.value,
    ...rowsArgs.value,
  );
});

/**
 * While a pointer presses the chart, a new SVG waits and the one on screen stays.
 * The SVG is replaced whole (`v-html`), so replacing it between `mousedown` and
 * `mouseup` would remove the bar that was pressed and the click would not reach
 * it, even when only the edges' look changed (`highlightTaskId`, `depEmphasis`).
 * The latest SVG is drawn once the press ends. The canvas path is not held: it
 * finds the bar from the point, so a repaint loses nothing.
 */
/** The SVG on screen. Every SVG reaches it through `showSvg`, so a press holds them all alike. */
const shownSvg = ref('');
/** The SVG to show: the canvas's fallback SVG while the canvas refuses, the SVG path's otherwise. */
const svgSource = computed(() => canvasFallbackSvg.value || svg.value);

let pressing = false;
/** The pointer whose press is held: only its own end ends the press (another finger's does not). */
let pressPointerId: number | null = null;
/**
 * The window listeners that see the press end are on. Kept apart from
 * `pressing`: after a press ends they are off while `pressing` stays on until
 * the held SVG is drawn, and a new press in that gap must put them back on.
 */
let listening = false;
let heldSvg: string | null = null;
let releaseTimer: ReturnType<typeof setTimeout> | undefined;

function showSvg(markup: string) {
  if (pressing) {
    heldSvg = markup;
    return;
  }
  shownSvg.value = markup;
}

// null = deferred (viewport pending): keep the last painted SVG, no blanking.
watch(svgHtml, (v) => { if (v !== null) svg.value = v; }, { immediate: true });
watch(svgSource, showSvg, { immediate: true });

/** The pressing pointer's own events that end its press (`lostpointercapture` if its up was lost). */
const pressEndEvents = ['pointerup', 'pointercancel', 'lostpointercapture'] as const;

/** Puts the window listeners on or off, only when they are not so already. */
function listenForPressEnd(on: boolean) {
  if (listening === on || typeof window === 'undefined') return;
  listening = on;
  if (on) {
    for (const type of pressEndEvents) window.addEventListener(type, endPressFor, { capture: true });
    window.addEventListener('pointermove', endPressIfReleased, { capture: true });
    window.addEventListener('blur', endPress);
  } else {
    for (const type of pressEndEvents) window.removeEventListener(type, endPressFor, { capture: true });
    window.removeEventListener('pointermove', endPressIfReleased, { capture: true });
    window.removeEventListener('blur', endPress);
  }
}

/**
 * The chart's root, in the capture phase: a press on a task's bar starts holding
 * new SVGs. A press anywhere else (the scroll bar, the chart's empty space) does
 * not: holding there would only stop the rows from being drawn while scrolling.
 * While a press is held, another pointer's press leaves it as it is.
 */
function onPointerDownCapture(e: PointerEvent) {
  if (useCanvas.value && !canvasFallbackSvg.value) return;
  if (!(e.target instanceof Element) || !e.target.closest('[data-task-id]')) return;
  if (listening) return;
  if (releaseTimer !== undefined) clearTimeout(releaseTimer);
  releaseTimer = undefined;
  pressing = true;
  pressPointerId = e.pointerId;
  listenForPressEnd(true);
}

/** `pointerup`, `pointercancel` or `lostpointercapture`: ends the press if it is the pressing pointer's. */
function endPressFor(e: PointerEvent) {
  if (e.pointerId === pressPointerId) endPress();
}

/**
 * The press ended (`pointerup`, `pointercancel`, or the window lost focus). The
 * `mouseup` and `click` come after `pointerup` in the same task, so the held SVG
 * is drawn in the next one, after the click has reached the bar.
 */
function endPress() {
  if (!listening) return;
  listenForPressEnd(false);
  pressPointerId = null;
  if (releaseTimer !== undefined) clearTimeout(releaseTimer);
  releaseTimer = setTimeout(drawHeldSvg, 0);
}

/** A `pointerup` the chart did not see (released outside the page): the buttons are up. */
function endPressIfReleased(e: PointerEvent) {
  if (e.pointerId === pressPointerId && e.buttons === 0) endPress();
}

function drawHeldSvg() {
  releaseTimer = undefined;
  pressing = false;
  if (heldSvg !== null) {
    shownSvg.value = heldSvg;
    heldSvg = null;
  }
}

onBeforeUnmount(() => {
  listenForPressEnd(false);
  pressPointerId = null;
  if (releaseTimer !== undefined) clearTimeout(releaseTimer);
  releaseTimer = undefined;
  pressing = false;
  heldSvg = null;
});

/**
 * `render_svg` answers a blank chart to both "no tasks" and "input refused".
 * `render_svg_error` is the channel that tells them apart, so a refusal reaches
 * the same role="alert" the Canvas path already uses instead of silently
 * showing an empty chart.
 */
const svgFailure = computed<RenderFailure | null>(() => {
  if (!ready.value || props.tasks.length === 0 || useCanvas.value) return null;
  // Only a blank chart can be hiding a refusal, and `render_svg` returns this
  // exact markup when it refuses — so the happy path never pays a second parse.
  if (svgHtml.value !== emptySvgMarkup.value) return null;
  // The same options are passed too: an unreadable `today` or offset refuses
  // the render the same way an unreadable task does, and only this channel says so.
  const reported = render_svg_error(
    JSON.stringify(props.tasks),
    JSON.stringify(props.deps ?? []),
    optionsJson.value,
    ...rowsArgs.value,
  );
  return reported ? parseRenderError(reported) : null;
});

const displayError = computed(() => canvasError.value || svgFailure.value?.message || '');

function resetCanvas(canvas: HTMLCanvasElement | null) {
  hitRegions.value = [];
  resetCanvasElement(canvas);
}

function clearCanvasFailure() {
  canvasFallbackSvg.value = '';
  canvasError.value = '';
  canvasFailure.value = null;
}

function renderCanvasFallback(failure: RenderFailure) {
  canvasFailure.value = failure;
  let fallbackSvg = '';
  if (isCanvasCapacityError(failure)) {
    try {
      // Every option goes with it: left out, the SVG the canvas falls back to
      // would bring the legend back or lay out other rows, and not match the
      // height reserved for it.
      fallbackSvg = render_svg(
        JSON.stringify(props.tasks),
        JSON.stringify(props.deps ?? []),
        // In the chart's own area the fallback scrolls inside min(70vh, 600px),
        // so it draws at most that much; in the caller's area it scrolls with
        // the area, and draws the area's whole view.
        chartOptionsJson({
          scroll_y: scrollY.value,
          client_height: outerScroll.value ? clientHeight.value : Math.min(clientHeight.value, 600),
        }),
        ...rowsArgs.value,
      );
    } catch {
      // resolveCanvasFailure turns a failed fallback into a visible error.
    }
  }
  const resolution = resolveCanvasFailure(failure, fallbackSvg, emptySvgMarkup.value);
  if (resolution.mode === 'svg') {
    canvasFallbackSvg.value = resolution.svg;
    canvasError.value = '';
  } else {
    canvasFallbackSvg.value = '';
    canvasError.value = resolution.message;
  }
}

watch([scrollY, clientHeight], () => {
  if (canvasFallbackSvg.value && canvasFailure.value) {
    renderCanvasFallback(canvasFailure.value);
  }
});

async function paintCanvas() {
  const json = canvasCommandsJson.value;
  if (!json) {
    resetCanvas(canvasRef.value);
    clearCanvasFailure();
    return;
  }

  const buffer = parseCommandBuffer(json);
  if (buffer.error) {
    // Still refused: draw the fallback again where it is. Bringing the canvas
    // back first only to refuse again would remove the fallback SVG, and with
    // it a bar being pressed.
    resetCanvas(canvasRef.value);
    renderCanvasFallback({ message: buffer.error, code: buffer.code });
    return;
  }

  let canvas = canvasRef.value;
  if (!canvas) {
    // A fallback/error replaces the canvas with v-if. Clear it first, then
    // wait for Vue to mount a fresh canvas before replaying recovered output.
    clearCanvasFailure();
    await nextTick();
    canvas = canvasRef.value;
    if (!canvas) return;
  }

  clearCanvasFailure();

  // 裏打ちは devicePixelRatio 倍にし、CSS の寸法は変えない。描画の命令は CSS の
  // 座標のままなので、setTransform で裏打ちの倍率を掛けて合わせる。
  const cssWidth = buffer.viewport_width;
  const cssHeight = buffer.viewport_height;
  const backing = backingSize(cssWidth, cssHeight, pixelRatio.value);
  canvas.width = backing.width;
  canvas.height = backing.height;
  canvas.style.width = `${cssWidth}px`;
  canvas.style.height = `${cssHeight}px`;
  canvasCssSize = { width: cssWidth, height: cssHeight };

  const ctx = canvas.getContext('2d');
  if (!ctx) {
    resetCanvas(canvas);
    return;
  }
  if (cssWidth > 0 && cssHeight > 0) {
    ctx.setTransform(backing.width / cssWidth, 0, 0, backing.height / cssHeight, 0, 0);
  }
  const result = replayCommands(ctx, buffer);
  hitRegions.value = result.hitRegions;
  // The bars may have moved from under a pointer that has not moved
  if (hoverPoint) scheduleHoverCheck();
}

watch(canvasCommandsJson, () => { void nextTick().then(paintCanvas); }, { immediate: true });

/**
 * devicePixelRatio が途中で変わったら描き直す。窓を倍率の違う画面へ移した時や、
 * 拡大率を変えた時に変わる。追わないと、変わる前の倍率の裏打ちが引き伸ばされ、
 * 直す前と同じくぼやける。変わるのは稀で、描き直しは一回で済む。
 * 変化は `(resolution: Ndppx)` の matchMedia で知る。一致が外れたら今の値で
 * 問い直し、次の変化を待つ。
 */
const pixelRatio = ref(currentPixelRatio());
let pixelRatioQuery: MediaQueryList | null = null;

function currentPixelRatio(): number {
  if (typeof window === 'undefined') return 1;
  return window.devicePixelRatio || 1;
}

function stopWatchingPixelRatio() {
  pixelRatioQuery?.removeEventListener('change', onPixelRatioChange);
  pixelRatioQuery = null;
}

function watchPixelRatio() {
  stopWatchingPixelRatio();
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
  pixelRatioQuery = window.matchMedia(`(resolution: ${currentPixelRatio()}dppx)`);
  pixelRatioQuery.addEventListener('change', onPixelRatioChange);
}

function onPixelRatioChange() {
  pixelRatio.value = currentPixelRatio();
  watchPixelRatio();
}

onMounted(watchPixelRatio);
onBeforeUnmount(stopWatchingPixelRatio);

watch(pixelRatio, () => {
  if (canvasRef.value && canvasCommandsJson.value) void paintCanvas();
});

/**
 * A palette colour, or a row's `color`, written as `var(--name)` is read off the canvas's computed
 * style once, when the canvas is painted; the SVG path writes it as it is and
 * the browser follows the token. So while the canvas paints a palette that
 * names a `var()`, watch what a theme switch usually changes and paint again:
 * the `prefers-color-scheme` query, and the `class`, `style` and `data-*`
 * attributes of every ancestor of the chart up to `<html>` (a theme is put on
 * `<html>`, `<body>` or a wrapper, and a custom property is inherited only
 * from the ancestors). Each ancestor is watched on its own attributes, not its
 * subtree, so changes elsewhere in the page cost nothing. A token changed
 * another way is not seen: `repaint()`, or the palette passed again as a new
 * object, paints with the value it has now. Paints are gathered into one frame.
 */
const rootRef = ref<HTMLElement | null>(null);
const namesVar = (c: unknown) => typeof c === 'string' && c.includes('var(');
// A row's `color` is a palette colour too, added by the chart.
const paletteNamesVar = computed(
  () =>
    Object.values(props.palette ?? {}).some(namesVar) ||
    (props.rows ?? []).some((r) => r.kind === 'task' && namesVar(r.color)),
);
const paintsTokenColors = computed(
  () => useCanvas.value && !canvasFallbackSvg.value && paletteNamesVar.value,
);
let themeQuery: MediaQueryList | null = null;
let themeObserver: MutationObserver | null = null;
let repaintFrame = 0;

/** Paints the canvas again, once per frame however often it is asked. */
function repaint() {
  if (repaintFrame) return;
  const paint = () => {
    repaintFrame = 0;
    if (canvasRef.value && canvasCommandsJson.value) void paintCanvas();
  };
  if (typeof requestAnimationFrame === 'function') {
    repaintFrame = requestAnimationFrame(paint);
  } else {
    paint();
  }
}

function isThemeAttribute(name: string | null): boolean {
  return name === 'class' || name === 'style' || (name?.startsWith('data-') ?? false);
}

function stopWatchingTheme() {
  themeQuery?.removeEventListener('change', repaint);
  themeQuery = null;
  themeObserver?.disconnect();
  themeObserver = null;
}

function watchTheme() {
  stopWatchingTheme();
  if (typeof window === 'undefined' || !paintsTokenColors.value) return;
  if (typeof window.matchMedia === 'function') {
    themeQuery = window.matchMedia('(prefers-color-scheme: dark)');
    themeQuery.addEventListener('change', repaint);
  }
  if (typeof MutationObserver !== 'undefined' && rootRef.value) {
    themeObserver = new MutationObserver((records) => {
      if (records.some((r) => isThemeAttribute(r.attributeName))) repaint();
    });
    for (let el = rootRef.value.parentElement; el; el = el.parentElement) {
      themeObserver.observe(el, { attributes: true });
    }
  }
}

onMounted(watchTheme);
watch(paintsTokenColors, watchTheme);
// A new palette object, even with the same colours, paints with the tokens' values now.
watch(
  () => props.palette,
  () => {
    watchTheme();
    if (useCanvas.value) repaint();
  },
);
onBeforeUnmount(() => {
  stopWatchingTheme();
  if (repaintFrame && typeof cancelAnimationFrame === 'function') {
    cancelAnimationFrame(repaintFrame);
  }
  repaintFrame = 0;
});

defineExpose({ repaint });

function onScroll(e: Event) {
  syncScrollViewport(e.target as HTMLElement);
}

function onSvgClick(e: MouseEvent) {
  const el = (e.target as Element).closest('[data-task-id]');
  if (!el) return;
  const id = el.getAttribute('data-task-id');
  const task = props.tasks.find((t) => t.id === id);
  if (task) emitTaskClick(task);
}

/** The task whose hit region is under a point of the canvas given in client coordinates. */
function canvasTaskIdAt(clientX: number, clientY: number): string | null {
  const canvas = canvasRef.value;
  if (!canvas) return null;
  // 当たり判定の領域は CSS の座標なので、裏打ちの寸法ではなく CSS の寸法へ戻す。
  const point = cssPointFromClient(
    clientX,
    clientY,
    canvas.getBoundingClientRect(),
    canvasCssSize.width,
    canvasCssSize.height,
  );
  if (!point) return null;
  return findTaskAtPoint(hitRegions.value, point.x, point.y);
}

function onCanvasClick(e: MouseEvent) {
  const taskId = canvasTaskIdAt(e.clientX, e.clientY);
  if (!taskId) return;
  const task = props.tasks.find((t) => t.id === taskId);
  if (task) emitTaskClick(task);
}

function updatePointerOverTask() {
  hoverPending = false;
  hoverFrameId = 0;
  const point = hoverPoint;
  pointerOverTask.value =
    !!point && clickable.value && canvasTaskIdAt(point.clientX, point.clientY) !== null;
}

/**
 * The canvas has no element per bar to put a cursor on, so the pointer's moves
 * look up the hit region, at most once a frame, and the canvas's cursor follows.
 */
function onCanvasPointerMove(e: PointerEvent) {
  hoverPoint = { clientX: e.clientX, clientY: e.clientY };
  scheduleHoverCheck();
}

/**
 * Looks up the hit region under the pointer's last point in the next frame, at
 * most once a frame. Nothing to do while the pointer is outside the chart or no
 * one listens.
 */
function scheduleHoverCheck() {
  if (!hoverPoint || !clickable.value) {
    pointerOverTask.value = false;
    return;
  }
  if (hoverPending) return;
  hoverPending = true;
  if (typeof requestAnimationFrame === 'function') {
    const id = requestAnimationFrame(updatePointerOverTask);
    if (hoverPending) hoverFrameId = id;
  } else {
    updatePointerOverTask();
  }
}

function onCanvasPointerLeave() {
  if (hoverPending && hoverFrameId && typeof cancelAnimationFrame === 'function') {
    cancelAnimationFrame(hoverFrameId);
  }
  hoverPending = false;
  hoverFrameId = 0;
  hoverPoint = null;
  pointerOverTask.value = false;
}

onBeforeUnmount(onCanvasPointerLeave);
watch(clickable, () => {
  if (hoverPoint) scheduleHoverCheck();
});
</script>

<template>
  <div
    ref="rootRef"
    class="koyori-gantt"
    :class="{ 'koyori-gantt--clickable': clickable }"
    @pointerdown.capture="onPointerDownCapture"
    @click="(!useCanvas || canvasFallbackSvg) && onSvgClick($event)"
  >
    <div
      v-if="!ready"
      class="koyori-gantt-skeleton"
      :style="{ '--koyori-skeleton-label-w': skeletonLabelW, '--koyori-skeleton-bar-h': skeletonBarH }"
      aria-hidden="true"
    >
      <div v-for="task in props.tasks" :key="task.id" class="koyori-gantt-skeleton-row">
        <div class="koyori-gantt-skeleton-label" />
        <div class="koyori-gantt-skeleton-bar" :style="{ width: `${task.progress_pct}%` }" />
      </div>
    </div>
  <div
    v-else
    ref="scrollRef"
    class="koyori-gantt-scroll"
    :class="{
      'koyori-gantt-scroll--virtual': (requestedVirtualization || canvasFailure) && !outerScroll,
    }"
    @scroll="onScroll"
  >
    <div v-if="displayError" class="koyori-gantt-error" role="alert">
      Unable to render Gantt chart: {{ displayError }}
    </div>
    <div
      v-else
      class="koyori-gantt-inner"
      :style="{ height: `${chartHeight}px` }"
    >
      <canvas
        v-if="useCanvas && !canvasFallbackSvg"
        ref="canvasRef"
        class="koyori-gantt-canvas"
        :class="{ 'koyori-gantt-canvas--over-task': clickable && pointerOverTask }"
        role="img"
        aria-label="Gantt chart"
        @click="onCanvasClick"
        @pointermove="onCanvasPointerMove"
        @pointerleave="onCanvasPointerLeave"
      />
      <!-- eslint-disable-next-line vue/no-v-html -->
      <div v-else class="koyori-gantt-svg" v-html="shownSvg" />
    </div>
  </div>
  </div>
</template>

<style scoped>
.koyori-gantt-scroll {
  width: 100%;
  overflow: auto;
}
.koyori-gantt-scroll--virtual {
  max-height: min(70vh, 600px);
}
.koyori-gantt-inner {
  position: relative;
  width: 100%;
}
.koyori-gantt-error {
  padding: 12px;
  color: #991b1b;
}
.koyori-gantt-svg {
  position: absolute;
  top: 0;
  left: 0;
  width: 100%;
}
.koyori-gantt-canvas {
  position: absolute;
  top: 0;
  left: 0;
  display: block;
}
.koyori-gantt-svg :deep(svg) {
  display: block;
}
/* A bar (a task's group) shows the pointer cursor only while someone listens to
   `taskClick`; the canvas path sets its cursor from the hit test instead. */
.koyori-gantt--clickable .koyori-gantt-svg :deep([data-task-id]) {
  cursor: pointer;
}
.koyori-gantt-canvas--over-task {
  cursor: pointer;
}
/* Row metrics come from the crate via v-bind — see skeletonRowH above.
   The gap and the bar's minimum width are the skeleton's own, so they are
   named here once and the bar's max-width subtracts the names, never a
   hand-added total. */
.koyori-gantt-skeleton {
  --koyori-skeleton-gap: 4px;
  --koyori-skeleton-bar-min-w: 8px;
}
.koyori-gantt-skeleton-row {
  display: flex;
  align-items: center;
  height: v-bind(skeletonRowH);
  gap: var(--koyori-skeleton-gap);
}
.koyori-gantt-skeleton-label {
  width: var(--koyori-skeleton-label-w);
  height: 12px;
  border-radius: 4px;
  background: #e5e7eb;
  flex-shrink: 0;
}
.koyori-gantt-skeleton-bar {
  height: var(--koyori-skeleton-bar-h);
  min-width: var(--koyori-skeleton-bar-min-w);
  max-width: calc(
    100% - var(--koyori-skeleton-label-w) - var(--koyori-skeleton-gap)
      - var(--koyori-skeleton-bar-min-w)
  );
  border-radius: 4px;
  background: #d1d5db;
  animation: koyori-gantt-shimmer 1.4s ease-in-out infinite;
}
@keyframes koyori-gantt-shimmer {
  0%, 100% { opacity: 0.6; }
  50% { opacity: 1; }
}
</style>
