/**
 * @vitest-environment happy-dom
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineComponent, h, nextTick, ref } from 'vue';
import { mount, flushPromises } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import GanttChart from './GanttChart.vue';
import type { GanttTask } from './types.ts';
import { EMPTY_SVG_MARKUP } from './wasmContract';

// wasm の偽り方は GanttChart.pixelRatio.test.ts と同じ。canvas には、課題 t0 の棒を
// (10, 10)〜(60, 30) に一つだけ描く buffer を返す（当たり判定の領域はこの棒の矩形）。
const CSS_WIDTH = 300;
const CSS_HEIGHT = 120;
const renderCanvasMock = vi.fn(() =>
  JSON.stringify({
    viewport_width: CSS_WIDTH,
    viewport_height: CSS_HEIGHT,
    ops: [
      { GroupStart: { task_id: 't0' } },
      { FillRect: { x: 10, y: 10, w: 50, h: 20, color_id: 0, radius: 0 } },
      'GroupEnd',
    ],
    palette: { colors: [['BarBg', '#d1d5db']] },
  }),
);

vi.mock('@koyori-app/arc', () => ({
  default: vi.fn(() => Promise.resolve()),
  render_svg: () =>
    '<svg><g data-task-id="t0"><rect width="50" height="20"/></g><text>Task 0</text></svg>',
  render_svg_error: () => '',
  render_canvas_commands: (...args: unknown[]) => renderCanvasMock(...args),
  empty_svg_markup: () => EMPTY_SVG_MARKUP,
}));

const tasks: GanttTask[] = [
  { id: 't0', title: 'Task 0', progress_pct: 50, start: '2026-06-01', end: '2026-06-10' },
];

/** 何を呼ばれても受ける偽の 2D context（描いた物は見ない。当たり判定の領域だけを使う）。 */
const fakeContext = new Proxy({} as Record<string, unknown>, {
  get: (target, key) => {
    if (!(key in target)) target[key as string] = vi.fn();
    return target[key as string];
  },
  set: (target, key, value) => {
    target[key as string] = value;
    return true;
  },
});

async function settle() {
  await flushPromises();
  await nextTick();
  await nextTick();
}

async function mountChart(backend: 'svg' | 'canvas', onTaskClick?: (task: GanttTask) => void) {
  const wrapper = mount(GanttChart, {
    props: { tasks, backend, deviceTier: 'high', ...(onTaskClick ? { onTaskClick } : {}) },
    attachTo: document.body,
  });
  await settle();
  return wrapper;
}

const here = dirname(fileURLToPath(import.meta.url));
const sfc = readFileSync(join(here, 'GanttChart.vue'), 'utf8');

describe('棒の上の cursor（ARC-21）', () => {
  beforeEach(() => {
    renderCanvasMock.mockClear();
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
      fakeContext as unknown as CanvasRenderingContext2D,
    );
    // canvas は CSS の寸法のまま置かれているとする（当たり判定は CSS の座標で照らす）
    vi.spyOn(HTMLCanvasElement.prototype, 'getBoundingClientRect').mockReturnValue({
      left: 0,
      top: 0,
      right: CSS_WIDTH,
      bottom: CSS_HEIGHT,
      width: CSS_WIDTH,
      height: CSS_HEIGHT,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    } as DOMRect);
    // pointermove の当たり判定は次の frame で走るので、frame をすぐに回す
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
      cb(0);
      return 1;
    });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    document.body.innerHTML = '';
  });

  describe('SVG の背面', () => {
    it('taskClick を受ける者が居れば、課題の group（棒）だけに pointer の cursor を当てる', async () => {
      const wrapper = await mountChart('svg', vi.fn());
      expect(wrapper.classes()).toContain('koyori-gantt--clickable');
      // 棒は data-task-id を持つ group。名の列の text は持たないので、規則に当たらない
      expect(wrapper.find('[data-task-id="t0"]').exists()).toBe(true);
      expect(wrapper.find('text').element.closest('[data-task-id]')).toBeNull();
      // 当てる規則は、押せる時の class と課題の group に絞った物だけ
      expect(sfc).toMatch(
        /\.koyori-gantt--clickable \.koyori-gantt-svg :deep\(\[data-task-id\]\) \{\s*cursor: pointer;\s*\}/,
      );
      // 押せる時の class を前に持たぬ規則で、棒に cursor を当てていない
      expect(sfc).not.toMatch(/(?<!--clickable )\.koyori-gantt-svg :deep\(\[data-task-id\]\) \{/);
    });

    it('taskClick を受ける者が居なければ、棒の上でも既定の cursor のまま', async () => {
      const wrapper = await mountChart('svg');
      expect(wrapper.classes()).not.toContain('koyori-gantt--clickable');
    });

    it('受ける者を後から外すと、pointer も外れる', async () => {
      const listen = ref(true);
      const onTaskClick = vi.fn();
      const Parent = defineComponent({
        setup: () => () =>
          h(GanttChart, {
            tasks,
            backend: 'svg',
            deviceTier: 'high',
            ...(listen.value ? { onTaskClick } : {}),
          }),
      });
      const wrapper = mount(Parent, { attachTo: document.body });
      await settle();
      const root = () => wrapper.find('.koyori-gantt');
      expect(root().classes()).toContain('koyori-gantt--clickable');
      listen.value = false;
      await settle();
      expect(root().classes()).not.toContain('koyori-gantt--clickable');
      listen.value = true;
      await settle();
      expect(root().classes()).toContain('koyori-gantt--clickable');
    });

    it('棒を押すと、これまでどおり taskClick が届く', async () => {
      const onTaskClick = vi.fn();
      const wrapper = await mountChart('svg', onTaskClick);
      await wrapper.find('[data-task-id="t0"] rect').trigger('click');
      expect(onTaskClick).toHaveBeenCalledWith(tasks[0]);
    });
  });

  describe('canvas の背面', () => {
    it('taskClick を受ける者が居れば、棒の上で pointer、棒の外で既定の cursor', async () => {
      const wrapper = await mountChart('canvas', vi.fn());
      const canvas = wrapper.find('canvas');
      expect(canvas.exists()).toBe(true);

      await canvas.trigger('pointermove', { clientX: 20, clientY: 20 });
      expect(canvas.classes()).toContain('koyori-gantt-canvas--over-task');
      expect(sfc).toMatch(/\.koyori-gantt-canvas--over-task \{\s*cursor: pointer;\s*\}/);

      await canvas.trigger('pointermove', { clientX: 200, clientY: 100 });
      expect(canvas.classes()).not.toContain('koyori-gantt-canvas--over-task');

      await canvas.trigger('pointermove', { clientX: 20, clientY: 20 });
      await canvas.trigger('pointerleave');
      expect(canvas.classes()).not.toContain('koyori-gantt-canvas--over-task');
    });

    it('taskClick を受ける者が居なければ、棒の上でも既定の cursor のまま', async () => {
      const wrapper = await mountChart('canvas');
      const canvas = wrapper.find('canvas');
      await canvas.trigger('pointermove', { clientX: 20, clientY: 20 });
      expect(canvas.classes()).not.toContain('koyori-gantt-canvas--over-task');
    });

    it('当たり判定は一つの frame に一度だけ走る', async () => {
      const frames: FrameRequestCallback[] = [];
      vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
        frames.push(cb);
        return frames.length;
      });
      const wrapper = await mountChart('canvas', vi.fn());
      const canvas = wrapper.find('canvas');
      await canvas.trigger('pointermove', { clientX: 200, clientY: 100 });
      await canvas.trigger('pointermove', { clientX: 20, clientY: 20 });
      expect(frames.length).toBe(1);
      frames[0](0);
      await nextTick();
      // 間引いた後は、最後に動いた点（棒の上）で判じる
      expect(canvas.classes()).toContain('koyori-gantt-canvas--over-task');
    });
  });
});
