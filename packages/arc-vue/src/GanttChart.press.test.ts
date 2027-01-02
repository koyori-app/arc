/**
 * @vitest-environment happy-dom
 */
import { nextTick } from 'vue';
import { mount, flushPromises } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import GanttChart from './GanttChart.vue';
import type { GanttTask } from './types.ts';
import { EMPTY_SVG_MARKUP } from './wasmContract';

// 描いた SVG に、描いた時の強調（highlight_task_id）と課題の数を書き込む。
// 差し替えたかどうかは、棒の要素が同じ物のままかと、書き込んだ値で見る。
const renderSvgMock = vi.fn((tasksJson: string, _deps: string, optionsJson?: string) => {
  const options = optionsJson ? JSON.parse(optionsJson) : {};
  const highlight = options.highlight_task_id ?? '';
  const scrollY = options.scroll_viewport?.scroll_y ?? '';
  const count = (JSON.parse(tasksJson) as unknown[]).length;
  return `<svg data-highlight="${highlight}" data-scroll="${scrollY}" data-count="${count}"><g data-task-id="t0"><rect width="50" height="20"/></g><g data-task-id="t1"><rect width="50" height="20"/></g></svg>`;
});
const drawCanvas = (..._args: unknown[]) =>
  JSON.stringify({
    viewport_width: 300,
    viewport_height: 120,
    ops: [
      { GroupStart: { task_id: 't0' } },
      { FillRect: { x: 10, y: 10, w: 50, h: 20, color_id: 0, radius: 0 } },
      'GroupEnd',
    ],
    palette: { colors: [['BarBg', '#d1d5db']] },
  });
const renderCanvasMock = vi.fn(drawCanvas);

vi.mock('@koyori-app/arc', () => ({
  default: vi.fn(() => Promise.resolve()),
  render_svg: (...args: [string, string, string?]) => renderSvgMock(...args),
  render_svg_error: () => '',
  render_canvas_commands: (...args: unknown[]) => renderCanvasMock(...args),
  empty_svg_markup: () => EMPTY_SVG_MARKUP,
}));

const tasks: GanttTask[] = [
  { id: 't0', title: 'Task 0', progress_pct: 50, start: '2026-06-01', end: '2026-06-10' },
  { id: 't1', title: 'Task 1', progress_pct: 20, start: '2026-06-03', end: '2026-06-12' },
];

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

async function mountChart(extra: Record<string, unknown> = {}) {
  const onTaskClick = vi.fn();
  const wrapper = mount(GanttChart, {
    props: { tasks, backend: 'svg', deviceTier: 'high', onTaskClick, ...extra },
    attachTo: document.body,
  });
  await settle();
  return { wrapper, onTaskClick };
}

function svgRoot() {
  return document.querySelector('.koyori-gantt-svg svg') as SVGElement;
}

function bar(id: string) {
  return document.querySelector(`[data-task-id="${id}"] rect`) as Element;
}

/** 実の browser と同じ順で、押して離す（pointerdown・mousedown・pointerup・mouseup・click）。 */
function press(el: Element) {
  el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, buttons: 1 }));
  el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, buttons: 1 }));
}
/**
 * 離す。browser は pointerup・mouseup・click を同じ task の中で撃つが、listener の間に microtask
 * （Vue の DOM の更新を含む）が走る。その順を真似て、pointerup の後に microtask を流してから撃つ。
 */
async function release(el: Element) {
  el.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, buttons: 0 }));
  await flushPromises();
  await nextTick();
  const target = el.isConnected ? el : document.querySelector('.koyori-gantt-svg') ?? document.body;
  target.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
  target.dispatchEvent(new MouseEvent('click', { bubbles: true }));
}

describe('押している間は SVG を差し替えない（ARC-23）', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    renderSvgMock.mockClear();
    renderCanvasMock.mockClear();
    renderCanvasMock.mockImplementation(drawCanvas);
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
      fakeContext as unknown as CanvasRenderingContext2D,
    );
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    document.body.innerHTML = '';
  });

  it('mousedown と mouseup の間に highlightTaskId を変えても、押した棒の taskClick が一回目で届き、離した後に新しい強調で描く', async () => {
    const { wrapper, onTaskClick } = await mountChart();
    const pressed = bar('t0');
    press(pressed);

    await wrapper.setProps({ highlightTaskId: 't1' });
    await settle();
    // 押している間は差し替えない（押した棒の要素が残る）
    expect(pressed.isConnected, '押した棒の要素が消えた').toBe(true);
    expect(svgRoot().getAttribute('data-highlight')).toBe('');

    await release(pressed);
    expect(onTaskClick).toHaveBeenCalledTimes(1);
    expect(onTaskClick).toHaveBeenCalledWith(tasks[0]);

    // 離した後の次の task で、最新の値で一度だけ描く
    vi.runAllTimers();
    await settle();
    expect(svgRoot().getAttribute('data-highlight')).toBe('t1');
    expect(pressed.isConnected).toBe(false);
  });

  it('押している間に課題も変わったら、離した後に最新の値でまとめて一度だけ描く', async () => {
    const { wrapper } = await mountChart();
    press(bar('t0'));
    await wrapper.setProps({ highlightTaskId: 't1' });
    await wrapper.setProps({ tasks: [...tasks, { ...tasks[0], id: 't2' }] });
    await settle();
    expect(svgRoot().getAttribute('data-count')).toBe('2');

    await release(bar('t0'));
    vi.runAllTimers();
    await settle();
    expect(svgRoot().getAttribute('data-highlight')).toBe('t1');
    expect(svgRoot().getAttribute('data-count')).toBe('3');
  });

  it.each([
    ['pointercancel', () => window.dispatchEvent(new PointerEvent('pointercancel'))],
    ['window の blur', () => window.dispatchEvent(new Event('blur'))],
    ['ボタンを離した後の pointermove', () => window.dispatchEvent(new PointerEvent('pointermove', { buttons: 0 }))],
  ])('%s でも保留が解ける（描画が止まったままにならない）', async (_name, end) => {
    const { wrapper } = await mountChart();
    press(bar('t0'));
    await wrapper.setProps({ highlightTaskId: 't1' });
    await settle();
    expect(svgRoot().getAttribute('data-highlight')).toBe('');

    end();
    vi.runAllTimers();
    await settle();
    expect(svgRoot().getAttribute('data-highlight')).toBe('t1');
  });

  it('押していない時（keyboard の click など pointerdown の無い時）は、これまでどおりすぐに描く', async () => {
    const { wrapper } = await mountChart();
    await wrapper.setProps({ highlightTaskId: 't1' });
    await settle();
    expect(svgRoot().getAttribute('data-highlight')).toBe('t1');
  });

  it('押したまま外しても、window の listener と timer を残さない', async () => {
    const removeSpy = vi.spyOn(window, 'removeEventListener');
    const { wrapper } = await mountChart();
    press(bar('t0'));
    wrapper.unmount();
    const removed = removeSpy.mock.calls.map(([type]) => type);
    for (const type of ['pointerup', 'pointercancel', 'pointermove', 'blur']) {
      expect(removed, type).toContain(type);
    }
    expect(vi.getTimerCount()).toBe(0);
  });

  /** window に付いたままの listener の数（付けた数から外した数を引く）を、event の種類ごとに数える。 */
  function windowListenerBalance() {
    const add = vi.spyOn(window, 'addEventListener');
    const remove = vi.spyOn(window, 'removeEventListener');
    return (type: string) =>
      add.mock.calls.filter(([t]) => t === type).length -
      remove.mock.calls.filter(([t]) => t === type).length;
  }

  it.each([
    ['pointerup', () => window.dispatchEvent(new PointerEvent('pointerup', { buttons: 0 }))],
    ['pointercancel', () => window.dispatchEvent(new PointerEvent('pointercancel'))],
    ['window の blur', () => window.dispatchEvent(new Event('blur'))],
  ])(
    '離した直後、描く前に次の押しが来ても、その押しの %s で保留が解けて描き直す',
    async (_name, end) => {
      const balance = windowListenerBalance();
      const { wrapper } = await mountChart();
      press(bar('t0'));
      window.dispatchEvent(new PointerEvent('pointerup', { buttons: 0 }));
      // timer を進めず（描く前に）、すぐに次の押し
      press(bar('t0'));
      expect(balance('pointerup'), '次の押しの終わりを受ける listener が付いていない').toBe(1);
      await wrapper.setProps({ highlightTaskId: 't1' });
      await settle();
      expect(svgRoot().getAttribute('data-highlight')).toBe('');

      end();
      vi.runAllTimers();
      await settle();
      expect(svgRoot().getAttribute('data-highlight'), '保留が解けずに描画が止まった').toBe('t1');
      expect(balance('pointerup')).toBe(0);
    },
  );

  it('離した後、描く前に外しても、window の listener と timer を残さない', async () => {
    const balance = windowListenerBalance();
    const { wrapper } = await mountChart();
    press(bar('t0'));
    window.dispatchEvent(new PointerEvent('pointerup', { buttons: 0 }));
    expect(vi.getTimerCount()).toBe(1);
    wrapper.unmount();
    expect(vi.getTimerCount()).toBe(0);
    for (const type of ['pointerup', 'pointercancel', 'pointermove', 'blur']) {
      expect(balance(type), type).toBe(0);
    }
  });

  it('押して離すたびに、window の listener は一組だけ付いて外れる', async () => {
    const balance = windowListenerBalance();
    await mountChart();
    for (let i = 0; i < 3; i++) {
      press(bar('t0'));
      press(bar('t1'));
      expect(balance('pointerup'), `${i} 回目の押しの間`).toBe(1);
      window.dispatchEvent(new PointerEvent('pointerup', { buttons: 0 }));
      expect(balance('pointerup'), `${i} 回目を離した後`).toBe(0);
      vi.runAllTimers();
    }
  });

  it('課題の要素でない所（図の空白やスクロールの領域）を押した時は保留しない', async () => {
    const { wrapper } = await mountChart();
    for (const target of [svgRoot(), document.querySelector('.koyori-gantt-scroll')!]) {
      target.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, buttons: 1 }));
    }
    await wrapper.setProps({ highlightTaskId: 't1' });
    await settle();
    expect(svgRoot().getAttribute('data-highlight'), '押している間と見なして保留した').toBe('t1');
    expect(vi.getTimerCount()).toBe(0);
  });

  it('棒を押している間に別の pointer が押して離しても、押した pointer を離すまで保留し、その click が届く', async () => {
    const { wrapper, onTaskClick } = await mountChart();
    const pressed = bar('t0');
    pressed.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, buttons: 1, pointerId: 1 }));
    pressed.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, buttons: 1 }));
    await wrapper.setProps({ highlightTaskId: 't1' });
    await settle();

    // 別の指が棒と図の外を押して離す（pointerup、pointercancel、ボタンの離れた pointermove）
    bar('t1').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, buttons: 1, pointerId: 2 }));
    window.dispatchEvent(new PointerEvent('pointerup', { buttons: 0, pointerId: 2 }));
    window.dispatchEvent(new PointerEvent('pointercancel', { pointerId: 3 }));
    window.dispatchEvent(new PointerEvent('pointermove', { buttons: 0, pointerId: 2 }));
    vi.runAllTimers();
    await settle();
    expect(pressed.isConnected, '別の pointer の離れで差し替えた').toBe(true);
    expect(svgRoot().getAttribute('data-highlight')).toBe('');

    pressed.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, buttons: 0, pointerId: 1 }));
    await flushPromises();
    await nextTick();
    pressed.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
    pressed.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect(onTaskClick).toHaveBeenCalledTimes(1);
    expect(onTaskClick).toHaveBeenCalledWith(tasks[0]);
    vi.runAllTimers();
    await settle();
    expect(svgRoot().getAttribute('data-highlight')).toBe('t1');
  });

  it('押した pointer の lostpointercapture でも保留が解ける（離れが届かなかった時の戻し）', async () => {
    const { wrapper } = await mountChart();
    bar('t0').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, buttons: 1, pointerId: 7 }));
    await wrapper.setProps({ highlightTaskId: 't1' });
    await settle();
    window.dispatchEvent(new PointerEvent('lostpointercapture', { pointerId: 8 }));
    vi.runAllTimers();
    await settle();
    expect(svgRoot().getAttribute('data-highlight'), '別の pointer の物で解けた').toBe('');
    window.dispatchEvent(new PointerEvent('lostpointercapture', { pointerId: 7 }));
    vi.runAllTimers();
    await settle();
    expect(svgRoot().getAttribute('data-highlight')).toBe('t1');
  });

  /** canvas が容量超過で断る。断りの文は強調ごとに変わる（描く命令が変わったことにする）。 */
  function refuseCanvas() {
    renderCanvasMock.mockImplementation((...args: unknown[]) => {
      const options = JSON.parse((args[2] as string | undefined) ?? '{}');
      return JSON.stringify({
        viewport_width: 0,
        viewport_height: 0,
        ops: [],
        palette: { colors: [] },
        error: `canvas row count exceeds limit (${options.highlight_task_id ?? 'none'})`,
        code: 'canvas_capacity',
      });
    });
  }

  it('canvas の容量超過で出した SVG も、押したままスクロールで描き直す時は差し替えず、押した棒の click が届く', async () => {
    refuseCanvas();
    const { wrapper, onTaskClick } = await mountChart({ backend: 'canvas', deviceTier: 'low' });
    expect(wrapper.find('canvas').exists(), '容量超過で SVG に替わっていない').toBe(false);
    const scroller = document.querySelector('.koyori-gantt-scroll') as HTMLElement;
    const pressed = bar('t0');
    press(pressed);
    // 押したまま 5px 送る（スクロールの監視が代わりの SVG を描き直す）
    scroller.scrollTop = 5;
    scroller.dispatchEvent(new Event('scroll'));
    await settle();
    expect(renderSvgMock.mock.calls.some(([, , o]) => /"scroll_y":5\b/.test(o ?? ''))).toBe(true);
    expect(pressed.isConnected, '代わりの SVG が押している間に差し替わった').toBe(true);

    await release(pressed);
    expect(onTaskClick).toHaveBeenCalledTimes(1);
    vi.runAllTimers();
    await settle();
    expect(svgRoot().getAttribute('data-scroll')).toBe('5');
  });

  it('canvas の容量超過が続く間は、描く命令が変わっても代わりの SVG の場で描き直し、押した棒を外さない', async () => {
    refuseCanvas();
    const { wrapper, onTaskClick } = await mountChart({ backend: 'canvas' });
    expect(wrapper.find('canvas').exists()).toBe(false);
    const pressed = bar('t0');
    press(pressed);
    await wrapper.setProps({ highlightTaskId: 't1' });
    await settle();
    expect(renderSvgMock.mock.calls.some(([, , o]) => (o ?? '').includes('"t1"'))).toBe(true);
    expect(pressed.isConnected, '代わりの SVG の場が canvas に戻り、押した棒が外れた').toBe(true);
    expect(svgRoot().getAttribute('data-highlight')).toBe('');

    await release(pressed);
    expect(onTaskClick).toHaveBeenCalledTimes(1);
    vi.runAllTimers();
    await settle();
    expect(svgRoot().getAttribute('data-highlight')).toBe('t1');
  });

  it('canvas の背面は保留しない（押している間も描き直す）', async () => {
    const { wrapper } = await mountChart({ backend: 'canvas' });
    const canvas = wrapper.find('canvas').element;
    const before = renderCanvasMock.mock.calls.length;
    canvas.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, buttons: 1 }));
    await wrapper.setProps({ highlightTaskId: 't1' });
    await settle();
    expect(renderCanvasMock.mock.calls.length).toBeGreaterThan(before);
    expect(vi.getTimerCount()).toBe(0);
  });
});
