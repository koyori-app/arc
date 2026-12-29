export { default as GanttChart } from './GanttChart.vue';
export type { GanttTask, GanttDep, DepState, DepEnd, GanttRow, BarState, BarShape } from './types.ts';
export {
  replayCommands,
  parseCommandBuffer,
  findTaskAtPoint,
} from './replayCommands';
export type {
  ColorIdName,
  CommandBuffer,
  DrawOp,
  ReplayResult,
  TaskHitRegion,
} from './replayCommands';
export { loadLegendSpec } from './legend';
export type { LegendSpec, LegendTier, LegendProgressLine } from './legend';
export type {
  BarAlign,
  ChartOptions,
  DepEmphasis,
  DepFilter,
  LabelMode,
  LegendMode,
  PaletteOverrides,
  ProgressLineMode,
  RowColorPercent,
  RowColorProgress,
  Scale,
  ViewRange,
} from './options';
