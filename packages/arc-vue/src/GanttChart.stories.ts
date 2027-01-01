import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { action } from 'storybook/actions';
import { ref } from 'vue';
import GanttChart from './GanttChart.vue';
import type { GanttDep, GanttTask } from './types.ts';

const tasks: GanttTask[] = [
  { id: 't1', title: 'Design', progress_pct: 100, start: '2026-06-01', end: '2026-06-04' },
  { id: 't2', title: 'Backend API', progress_pct: 60, start: '2026-06-02', end: '2026-06-08' },
  { id: 't3', title: 'Frontend', progress_pct: 30, start: '2026-06-04', end: '2026-06-10' },
  { id: 't4', title: 'QA', progress_pct: 0, start: '2026-06-09', end: '2026-06-12' },
];

const deps: GanttDep[] = [
  { blocker_task_id: 't1', blocked_task_id: 't2' },
  { blocker_task_id: 't1', blocked_task_id: 't3' },
  { blocker_task_id: 't2', blocked_task_id: 't4' },
  { blocker_task_id: 't3', blocked_task_id: 't4' },
];

const meta: Meta<typeof GanttChart> = {
  component: GanttChart,
  title: 'GanttChart',
};

export default meta;
type Story = StoryObj<typeof GanttChart>;

const vrtArgs = { deviceTier: 'high' as const };

export const Default: Story = {
  args: {
    ...vrtArgs,
    tasks,
    deps,
    today: '2026-06-06',
  },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      return { args, onTaskClick: action('taskClick') };
    },
    template: '<GanttChart v-bind="args" @task-click="onTaskClick" />',
  }),
};

export const Empty: Story = {
  args: {
    ...vrtArgs,
    tasks: [],
  },
};

export const NoDependencies: Story = {
  args: {
    ...vrtArgs,
    tasks,
  },
};

// Progress-line (イナズマ線) edge cases, anchored at today = 2026-06-06.
// The status line should encode schedule variance at "today". The fix keys on
// progress == 0, NOT on "start is in the future":
//   - behind:   started, low progress      → jags LEFT (behind). Keep.
//   - on-track: straddles today            → near the today vertical. Keep.
//   - future0:  starts later, 0% (ANOMALY) → not started & not due ⇒ zero variance ⇒
//               should sit ON the today line. Currently jags RIGHT, falsely "ahead".
//               This is the only point the 形状是正 fix moves.
//   - future5:  starts later, 5% (CONTROL) → real work done early ⇒ genuinely ahead.
//               Must STAY to the right; the fix must NOT touch progress > 0.
// Pins current behavior as a visual baseline: after the fix, future0 moves to the
// today line while future5 stays put, proving the correction is surgical.
const progressLineTasks: GanttTask[] = [
  { id: 'behind', title: 'Behind schedule', progress_pct: 20, start: '2026-06-02', end: '2026-06-10' },
  { id: 'ontrack', title: 'On track', progress_pct: 50, start: '2026-06-03', end: '2026-06-09' },
  { id: 'future0', title: 'Future, not started', progress_pct: 0, start: '2026-06-10', end: '2026-06-14' },
  { id: 'future5', title: 'Future, 5% done', progress_pct: 5, start: '2026-06-11', end: '2026-06-16' },
];

export const ProgressLineEdgeCases: Story = {
  args: {
    ...vrtArgs,
    tasks: progressLineTasks,
    today: '2026-06-06',
  },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      return { args, onTaskClick: action('taskClick') };
    },
    template: '<GanttChart v-bind="args" @task-click="onTaskClick" />',
  }),
};

export const CanvasBackend: Story = {
  args: {
    ...vrtArgs,
    tasks,
    deps,
    today: '2026-06-06',
    backend: 'canvas',
  },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      return { args, onTaskClick: action('taskClick') };
    },
    template: '<GanttChart v-bind="args" @task-click="onTaskClick" />',
  }),
};

// A caller that hides the legend draws its own (see `loadLegendSpec`). The
// chart loses the band the legend took, so these two pin the shorter figure on
// each backend. The stories above are not changed.
export const LegendHidden: Story = {
  args: {
    ...vrtArgs,
    tasks,
    deps,
    today: '2026-06-06',
    legend: 'hidden',
  },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      return { args, onTaskClick: action('taskClick') };
    },
    template: '<GanttChart v-bind="args" @task-click="onTaskClick" />',
  }),
};

export const LegendHiddenCanvas: Story = {
  args: {
    ...vrtArgs,
    tasks,
    deps,
    today: '2026-06-06',
    legend: 'hidden',
    backend: 'canvas',
  },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      return { args, onTaskClick: action('taskClick') };
    },
    template: '<GanttChart v-bind="args" @task-click="onTaskClick" />',
  }),
};

// A caller that lays the chart beside its own list hides the title column and
// the percent labels, and usually the legend too. The days start half a bar
// in from the left edge of the chart.
export const LabelsHidden: Story = {
  args: {
    ...vrtArgs,
    tasks,
    deps,
    today: '2026-06-06',
    legend: 'hidden',
    rowLabels: 'hidden',
    percentLabels: 'hidden',
  },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      return { args, onTaskClick: action('taskClick') };
    },
    template: '<GanttChart v-bind="args" @task-click="onTaskClick" />',
  }),
};

export const LabelsHiddenCanvas: Story = {
  args: {
    ...vrtArgs,
    tasks,
    deps,
    today: '2026-06-06',
    legend: 'hidden',
    rowLabels: 'hidden',
    percentLabels: 'hidden',
    backend: 'canvas',
  },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      return { args, onTaskClick: action('taskClick') };
    },
    template: '<GanttChart v-bind="args" @task-click="onTaskClick" />',
  }),
};

// A caller that lays out its own rows beside its own list: group rows head the
// groups, the rows and the bars are its own sizes, and the bars sit low in
// their rows. The title column, the percent labels and the legend are off,
// as that caller draws them.
const externalRows = [
  { kind: 'group' as const },
  ...tasks.slice(0, 2).map((t) => ({ kind: 'task' as const, task_id: t.id })),
  { kind: 'group' as const },
  ...tasks.slice(2).map((t) => ({ kind: 'task' as const, task_id: t.id, height: 52 })),
];

export const ExternalRows: Story = {
  args: {
    ...vrtArgs,
    tasks,
    deps,
    today: '2026-06-06',
    legend: 'hidden',
    rowLabels: 'hidden',
    percentLabels: 'hidden',
    rows: externalRows,
    rowHeight: 40,
    headerHeight: 48,
    barHeight: 18,
    barAlign: 'bottom',
  },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      return { args, onTaskClick: action('taskClick') };
    },
    template: '<GanttChart v-bind="args" @task-click="onTaskClick" />',
  }),
};

export const ExternalRowsCanvas: Story = {
  args: { ...ExternalRows.args, backend: 'canvas' },
  render: ExternalRows.render,
};

// A caller that draws with its own design tokens: the colours are `var(--…)`
// of tokens set on a wrapper, and the canvas resolves them off its style.
const tokenStyle = [
  '--demo-surface: #faf8f5',
  '--demo-surface-hover: #f1edf7',
  '--demo-accent: #7c5cbf',
  '--demo-border: #e4dfe9',
  '--demo-text-muted: #8a8296',
  '--demo-danger: #c2413a',
  '--demo-warn-bg: #fbe9d9',
].join('; ');

const tokenPalette = {
  HeaderBg: 'var(--demo-surface)',
  GroupRow: 'var(--demo-surface-hover)',
  TierMid: 'var(--demo-accent)',
  Grid: 'var(--demo-border)',
  GridLabel: 'var(--demo-text-muted)',
};

export const PaletteFromTokens: Story = {
  args: { ...ExternalRows.args, palette: tokenPalette },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      return { args, tokenStyle, onTaskClick: action('taskClick') };
    },
    template:
      '<div :style="tokenStyle"><GanttChart v-bind="args" @task-click="onTaskClick" /></div>',
  }),
};

export const PaletteFromTokensCanvas: Story = {
  args: { ...PaletteFromTokens.args, backend: 'canvas' },
  render: PaletteFromTokens.render,
};

// The day scale a caller draws beside its own list: every day's number and
// weekday (in the caller's words), weekend bands, a wider day, and a header
// tall enough for the month, the number and the weekday.
export const DayScale: Story = {
  args: {
    ...PaletteFromTokens.args,
    scale: 'day',
    pxPerDay: 32,
    headerHeight: 48,
    weekendDays: [5, 6],
    weekdayLabels: ['月', '火', '水', '木', '金', '土', '日'],
    palette: { ...tokenPalette, Weekend: 'var(--demo-surface-hover)' },
  },
  render: PaletteFromTokens.render,
};

export const DayScaleCanvas: Story = {
  args: { ...DayScale.args, backend: 'canvas' },
  render: PaletteFromTokens.render,
};

// The marks a caller's rows carry: a hard deadline's diamond, a bar outlined in
// its state, a note past a bar whose target runs past its deadline, and a task
// with only a deadline drawn as a dot with a line to its diamond.
const markedRows = [
  { kind: 'group' as const },
  { kind: 'task' as const, task_id: 't1', state: 'done' as const },
  { kind: 'task' as const, task_id: 't2', state: 'normal' as const, hard_deadline: '2026-06-09' },
  { kind: 'group' as const },
  {
    kind: 'task' as const,
    task_id: 't3',
    state: 'warn' as const,
    hard_deadline: '2026-06-08',
    note: '目安 6/10 が厳守 6/8 を越えた',
  },
  {
    kind: 'task' as const,
    task_id: 't4',
    shape: 'point' as const,
    state: 'normal' as const,
    hard_deadline: '2026-06-14',
  },
];

export const BarMarks: Story = {
  args: {
    ...DayScale.args,
    rows: markedRows,
    palette: {
      ...tokenPalette,
      Weekend: 'var(--demo-surface-hover)',
      BarStroke: 'var(--demo-accent)',
      HardDeadline: 'var(--demo-danger)',
      WarnBg: 'var(--demo-warn-bg)',
      WarnStroke: 'var(--demo-danger)',
    },
  },
  render: PaletteFromTokens.render,
};

export const BarMarksCanvas: Story = {
  args: { ...BarMarks.args, backend: 'canvas' },
  render: PaletteFromTokens.render,
};

// A view of a week: the bars that run on past it are cut at its edges and
// marked with the day they run on to.
export const ViewRange: Story = {
  args: { ...BarMarks.args, view: { from: '2026-06-03', to: '2026-06-09' } },
  render: PaletteFromTokens.render,
};

export const ViewRangeCanvas: Story = {
  args: { ...ViewRange.args, backend: 'canvas' },
  render: PaletteFromTokens.render,
};

// The progress line by row, the rules a caller turns on: out from the today
// line to each row that is late or ahead, back at its bottom edge, and on the
// today line for a done row, a row not yet started and a group row.
export const ProgressLineByRow: Story = {
  args: { ...BarMarks.args, progressLine: 'by_row' },
  render: PaletteFromTokens.render,
};

export const ProgressLineByRowCanvas: Story = {
  args: { ...ProgressLineByRow.args, backend: 'canvas' },
  render: PaletteFromTokens.render,
};

// A dense chart of styled edges, the shape a task list draws: one blocker
// with many blocked tasks, several blockers whose bars end on nearby days, a
// delayed edge, an edge from a folded group row, and the today line with the
// progress line drawn by row over them.
const denseTasks: GanttTask[] = [
  { id: 'd0', title: 'Infra', progress_pct: 50, start: '2026-06-01', end: '2026-06-09' },
  { id: 'd1', title: 'Schema', progress_pct: 100, start: '2026-06-01', end: '2026-06-05' },
  { id: 'd2', title: 'Auth', progress_pct: 40, start: '2026-06-01', end: '2026-06-03' },
  { id: 'd3', title: 'API A', progress_pct: 30, start: '2026-06-03', end: '2026-06-12' },
  { id: 'd4', title: 'API B', progress_pct: 20, start: '2026-06-03', end: '2026-06-13' },
  { id: 'd5', title: 'API C', progress_pct: 10, start: '2026-06-03', end: '2026-06-14' },
  { id: 'd6', title: 'Client', progress_pct: 0, start: '2026-06-06', end: '2026-06-09' },
  { id: 'd7', title: 'Docs', progress_pct: 0, start: '2026-06-06', end: '2026-06-10' },
  { id: 'd8', title: 'Release', progress_pct: 0, start: '2026-06-14', end: '2026-06-16' },
  { id: 'd9', title: 'QA 1', progress_pct: 0, start: '2026-06-10', end: '2026-06-12' },
  { id: 'd10', title: 'QA 2', progress_pct: 0, start: '2026-06-10', end: '2026-06-12' },
  { id: 'd11', title: 'QA 3', progress_pct: 0, start: '2026-06-10', end: '2026-06-12' },
];
const denseDeps: GanttDep[] = [
  // one blocker, many blocked
  { blocker_task_id: 'd1', blocked_task_id: 'd3', state: 'done' },
  { blocker_task_id: 'd1', blocked_task_id: 'd4', state: 'done' },
  { blocker_task_id: 'd1', blocked_task_id: 'd5', state: 'done' },
  { blocker_task_id: 'd1', blocked_task_id: 'd6', state: 'done' },
  { blocker_task_id: 'd1', blocked_task_id: 'd7', state: 'done' },
  // a delayed edge: the blocked task has started, the blocker is not done
  { blocker_task_id: 'd2', blocked_task_id: 'd3', state: 'delayed', note: 'Auth 待ち' },
  // blockers ending on nearby days, all into one task
  { blocker_task_id: 'd3', blocked_task_id: 'd8', state: 'normal' },
  { blocker_task_id: 'd4', blocked_task_id: 'd8', state: 'normal' },
  { blocker_task_id: 'd5', blocked_task_id: 'd8', state: 'normal' },
  // one blocker into a run of rows below it
  { blocker_task_id: 'd6', blocked_task_id: 'd9', state: 'normal' },
  { blocker_task_id: 'd6', blocked_task_id: 'd10', state: 'normal' },
  { blocker_task_id: 'd6', blocked_task_id: 'd11', state: 'normal' },
  // a blocker ending on the same day as Client (6/9), its trunk over the same rows
  { blocker_task_id: 'd0', blocked_task_id: 'd8', state: 'normal' },
  // from a folded group row (row 0) into tasks far below
  { blocker_task_id: 'x', blocked_task_id: 'd7', state: 'normal', blocker_at: { row: 0, day: '2026-06-01' } },
  { blocker_task_id: 'y', blocked_task_id: 'd9', state: 'normal', blocker_at: { row: 0, day: '2026-06-01' } },
];
const denseRows = [
  { kind: 'group' as const },
  ...denseTasks.map((t) => ({ kind: 'task' as const, task_id: t.id })),
];

export const DenseDependencies: Story = {
  args: {
    ...vrtArgs,
    tasks: denseTasks,
    deps: denseDeps,
    rows: denseRows,
    today: '2026-06-08',
    progressLine: 'by_row',
    scale: 'day',
    pxPerDay: 32,
    headerHeight: 48,
    legend: 'hidden',
  },
  render: Default.render,
};

export const DenseDependenciesCanvas: Story = {
  args: { ...DenseDependencies.args, backend: 'canvas' },
  render: Default.render,
};

// The same chart with one task highlighted: Client's edges, in and out, drawn
// strong, the others faint.
export const DenseDependenciesHighlight: Story = {
  args: { ...DenseDependencies.args, highlightTaskId: 'd6' },
  render: Default.render,
};

export const DenseDependenciesHighlightCanvas: Story = {
  args: { ...DenseDependenciesHighlight.args, backend: 'canvas' },
  render: Default.render,
};

// A caller that highlights the task clicked on the chart: the chart only draws
// the id it is given, and the caller keeps it as its selection.
export const DenseDependenciesClickToHighlight: Story = {
  args: { ...DenseDependencies.args },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      const selected = ref<string | null>(null);
      const onTaskClick = (task: GanttTask) => {
        selected.value = selected.value === task.id ? null : task.id;
      };
      return { args, selected, onTaskClick };
    },
    template:
      '<GanttChart v-bind="args" :highlight-task-id="selected" @task-click="onTaskClick" />',
  }),
};

// Many edges round their rows: the blocked tasks start before their blocker
// ends, as tasks planned side by side do. The edges of one blocker share one
// trunk, and each turns off at its row's border back to the bar's head
// (docs/design/dep-routing.md, 3.6).
const detourTasks: GanttTask[] = [
  { id: 'w0', title: 'Plan', progress_pct: 60, start: '2026-06-01', end: '2026-06-12' },
  { id: 'w1', title: 'Review', progress_pct: 20, start: '2026-06-04', end: '2026-06-12' },
  { id: 'w2', title: 'API', progress_pct: 40, start: '2026-06-02', end: '2026-06-08' },
  { id: 'w3', title: 'Schema', progress_pct: 100, start: '2026-06-03', end: '2026-06-06' },
  { id: 'w4', title: 'UI', progress_pct: 10, start: '2026-06-04', end: '2026-06-10' },
  { id: 'w5', title: 'Docs', progress_pct: 0, start: '2026-06-05', end: '2026-06-09' },
  { id: 'w6', title: 'QA', progress_pct: 0, start: '2026-06-07', end: '2026-06-11' },
  { id: 'w7', title: 'Ops', progress_pct: 0, start: '2026-06-08', end: '2026-06-11' },
  { id: 'w8', title: 'Release', progress_pct: 0, start: '2026-06-13', end: '2026-06-15' },
];
const detourDeps: GanttDep[] = [
  { blocker_task_id: 'w0', blocked_task_id: 'w2', state: 'normal' },
  { blocker_task_id: 'w0', blocked_task_id: 'w3', state: 'normal' },
  { blocker_task_id: 'w0', blocked_task_id: 'w4', state: 'delayed', note: 'Plan 待ち' },
  { blocker_task_id: 'w0', blocked_task_id: 'w5', state: 'normal' },
  { blocker_task_id: 'w0', blocked_task_id: 'w8', state: 'normal' },
  { blocker_task_id: 'w1', blocked_task_id: 'w6', state: 'normal' },
  { blocker_task_id: 'w1', blocked_task_id: 'w7', state: 'normal' },
  { blocker_task_id: 'w3', blocked_task_id: 'w5', state: 'done' },
];
const detourRows = detourTasks.map((t) => ({ kind: 'task' as const, task_id: t.id }));

export const DetourDependencies: Story = {
  args: {
    ...vrtArgs,
    tasks: detourTasks,
    deps: detourDeps,
    rows: detourRows,
    today: '2026-06-06',
    scale: 'day',
    pxPerDay: 32,
    headerHeight: 48,
    legend: 'hidden',
  },
  render: Default.render,
};

export const DetourDependenciesCanvas: Story = {
  args: { ...DetourDependencies.args, backend: 'canvas' },
  render: Default.render,
};

// The tiered weighting: the delayed edge dark and thick, the other open edges
// faint and thin, the done edge as it is (docs/design/dep-routing.md, 3.7).
export const DetourDependenciesTiered: Story = {
  args: { ...DetourDependencies.args, depEmphasis: 'tiered' },
  render: Default.render,
};

export const DetourDependenciesTieredCanvas: Story = {
  args: { ...DetourDependenciesTiered.args, backend: 'canvas' },
  render: Default.render,
};

// Only the delayed edges (docs/design/dep-routing.md, 3.8).
export const DetourDependenciesDelayedOnly: Story = {
  args: { ...DetourDependenciesTiered.args, depFilter: 'delayed' },
  render: Default.render,
};

// Only the highlighted task's edges.
export const DetourDependenciesSelectedOnly: Story = {
  args: { ...DetourDependencies.args, depFilter: 'selected', highlightTaskId: 'w0' },
  render: Default.render,
};

// Bars in the colours a caller's rows give them, such as each task's status
// colour: pale (white, yellow), dark (navy) and a token, one row warned. Each
// bar keeps an outline in its state's colour, and the label inside reads over
// a halo whatever the colour.
const statusStyle = [tokenStyle, '--demo-status-doing: #0ea5e9'].join('; ');
const coloredRows = [
  { kind: 'task' as const, task_id: 't1', color: '#ffffff' },
  { kind: 'task' as const, task_id: 't2', color: '#ffff00', state: 'warn' as const, note: '遅れ' },
  { kind: 'task' as const, task_id: 't3', color: '#1e3a8a' },
  { kind: 'task' as const, task_id: 't4', color: 'var(--demo-status-doing)' },
];

const statusRender: Story['render'] = (args) => ({
  components: { GanttChart },
  setup() {
    return { args, statusStyle, onTaskClick: action('taskClick') };
  },
  template:
    '<div :style="statusStyle"><GanttChart v-bind="args" @task-click="onTaskClick" /></div>',
});

export const RowColors: Story = {
  args: { ...vrtArgs, tasks, deps, rows: coloredRows, today: '2026-06-06' },
  render: statusRender,
};

export const RowColorsCanvas: Story = {
  args: { ...RowColors.args, backend: 'canvas' },
  render: statusRender,
};

// The same rows, the whole bar in the colour and the progress as a line under
// it; no percent labels on the coloured rows.
export const RowColorsLine: Story = {
  args: { ...RowColors.args, rowColorProgress: 'line', rowColorPercent: 'hidden' },
  render: statusRender,
};

export const RowColorsLineCanvas: Story = {
  args: { ...RowColorsLine.args, backend: 'canvas' },
  render: statusRender,
};

export const MonthScale: Story = {
  args: { ...vrtArgs, tasks, deps, today: '2026-06-06', scale: 'month', pxPerDay: 8 },
  render: Default.render,
};

// 使う側の一覧と図を、一つの縦のスクロール域に並べる。低性能の端末の形でも、図は内側のスクロール域を持たず、
// 域の見える分の行だけを描き、各行は一覧の同じ行と並ぶ。
const scrollTasks: GanttTask[] = Array.from({ length: 200 }, (_, i) => ({
  id: `s${i}`,
  title: `Task ${i + 1}`,
  progress_pct: (i * 17) % 100,
  start: `2026-06-${String(1 + (i % 14)).padStart(2, '0')}`,
  end: `2026-06-${String(5 + (i % 14)).padStart(2, '0')}`,
}));

export const ScrollContainerWithList: Story = {
  args: {
    deviceTier: 'low',
    tasks: scrollTasks,
    rowLabels: 'hidden',
    legend: 'hidden',
    rowHeight: 40,
    barHeight: 16,
  },
  render: (args) => ({
    components: { GanttChart },
    setup() {
      const area = ref<HTMLElement | null>(null);
      return { args, area };
    },
    template: `
      <div ref="area" data-testid="scroll-area" style="height: 400px; overflow: auto; display: flex; border: 1px solid #e5e7eb;">
        <ol style="flex: none; width: 160px; margin: 0; padding: 0; list-style: none; border-right: 1px solid #e5e7eb;">
          <li style="height: 30px;"></li>
          <li
            v-for="t in args.tasks"
            :key="t.id"
            :data-row="t.id"
            style="height: 40px; display: flex; align-items: center; padding: 0 8px; font: 12px sans-serif; border-top: 1px solid #f3f4f6; box-sizing: border-box;"
          >{{ t.title }}</li>
        </ol>
        <div style="flex: 1; min-width: 0;">
          <GanttChart v-bind="args" :scroll-container="area" />
        </div>
      </div>
    `,
  }),
};

// canvas の容量（一辺 16384px）を越える図は SVG へ落ちる。外の域があれば、落ちた先も内側の縛りを持たず、外の域で送る。
// 範囲の長い課題を一つ混ぜて、図の幅を上限より広げる。
export const ScrollContainerCanvasFallback: Story = {
  ...ScrollContainerWithList,
  args: {
    ...ScrollContainerWithList.args,
    backend: 'canvas',
    tasks: [
      ...scrollTasks,
      { id: 'far', title: 'Long tail', progress_pct: 0, start: '2026-06-01', end: '2028-03-01' },
    ],
  },
};
