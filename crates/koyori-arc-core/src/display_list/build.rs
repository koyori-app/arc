use chrono::{Datelike, Duration, NaiveDate, Weekday};
use std::collections::HashMap;

use crate::graph::{
    BarShape, BarState, DepEdge, DepEnd, DepState, GanttDep, GanttGraph, GanttRow, GanttTask,
    TaskRow,
};
use crate::progress::{by_row_bend, progress_line, progress_line_by_row};

use super::constants::*;
use super::legend::{tier_fill_color, PROGRESS_LABEL, TIER_ITEMS};
use super::rows::RowPlan;
use super::text_metrics::{text_width_px, text_width_weighted_px, truncate_to_width};
use super::types::*;

/// Compute inclusive row index window `[first, last]` for virtualization.
/// Returns `None` when all rows should be rendered (`scroll_viewport` absent).
pub fn compute_row_window(
    scroll_viewport: Option<ScrollViewport>,
    total_rows: usize,
) -> Option<(usize, usize)> {
    let scroll = scroll_viewport?;
    if total_rows == 0 {
        return Some((0, 0));
    }
    let max_row = total_rows - 1;
    let first_visible = ((scroll.scroll_y - HEADER_H).max(0.0) / ROW_H).floor() as usize;
    let last_visible =
        ((scroll.scroll_y + scroll.client_height - HEADER_H).max(0.0) / ROW_H).ceil() as usize;
    let first = first_visible.saturating_sub(ROW_BUFFER as usize);
    let last = (last_visible + ROW_BUFFER as usize).min(max_row);
    Some((first, last))
}

fn row_in_window(row: usize, window: Option<(usize, usize)>) -> bool {
    match window {
        None => true,
        Some((first, last)) => row >= first && row <= last,
    }
}

fn dep_incident_to_window(from_row: usize, to_row: usize, window: Option<(usize, usize)>) -> bool {
    match window {
        None => true,
        Some((first, last)) => {
            (from_row >= first && from_row <= last) || (to_row >= first && to_row <= last)
        }
    }
}

pub fn build_display_list(
    graph: &GanttGraph,
    epoch: NaiveDate,
    options: &ChartOptions,
) -> DisplayList {
    build_display_list_with_rows(graph, None, epoch, options)
}

/// `build_display_list` for a caller that lays out the rows itself: `rows` is
/// the chart's rows, top to bottom, task rows and group rows, and a task it
/// leaves out is not drawn. `None` is `build_display_list`. See
/// docs/design/external-rows.md.
pub fn build_display_list_with_rows(
    graph: &GanttGraph,
    rows: Option<&[GanttRow]>,
    epoch: NaiveDate,
    options: &ChartOptions,
) -> DisplayList {
    let ChartOptions {
        today,
        scroll_viewport,
        legend: legend_mode,
        percent_labels,
        scale,
        weekend,
        ..
    } = *options;
    let epoch = chart_epoch(epoch, &graph.deps, options);
    let plan = RowPlan::new(&graph.tasks, &graph.deps, rows, options);
    let header_h = plan.header_h;
    let bar_h = plan.bar_h;
    let axis = XAxis::of(options);
    let label_w = axis.label_w;

    let total_days = chart_days(&graph.tasks, &graph.deps, rows, epoch, options);
    let view_days = options.view.map(|_| total_days);
    // The x where the days a view shows end; past it only marks and notes.
    let days_right = axis.x(total_days as f64);
    let drawn_days = chart_drawn_days(&graph.tasks, epoch, total_days, options);

    // The legend's width does not depend on how many days there are, so a short
    // span would otherwise leave it running past the right edge of the viewBox.
    let legend = (legend_mode == LegendMode::Shown).then(legend_layout);
    let row_window = plan.window(scroll_viewport);

    // The styled edges are built once: their right edges hold up the chart's
    // width (every edge, whatever the filter or the window), and the drawn
    // ones are bundled into the edge layers (`dependency_layers`).
    let (task_map, row_map) = task_maps(&graph.tasks, &plan);
    let link_ctx = LinkContext {
        plan: &plan,
        axis: &axis,
        epoch,
        bar_h,
        view_days,
        days_right,
        row_window,
        rows,
    };
    // A highlighted task the chart does not show highlights nothing: one the
    // tasks do not have, and one the rows leave out. Read off the rows as laid
    // out, before the row window cuts them, so scrolling does not change it.
    let highlight = options
        .highlight_task_id
        .as_deref()
        .filter(|id| row_map.contains_key(id));
    let edge_style = EdgeStyle {
        highlight,
        emphasis: options.dep_emphasis,
        filter: options.dep_filter,
    };
    let styled_links: Vec<Option<StyledLink>> = graph
        .deps
        .iter()
        .map(|dep| {
            dep.is_styled()
                .then(|| {
                    styled_link(
                        &link_ctx,
                        dep,
                        Emphasis::of(dep, edge_style),
                        &task_map,
                        &row_map,
                    )
                })
                .flatten()
        })
        .collect();
    let links_right = styled_links
        .iter()
        .flatten()
        .map(|link| link.right)
        .fold(0.0, f64::max);
    let chart_w = chart_width_with(
        &graph.tasks,
        &graph.deps,
        rows,
        epoch,
        options,
        Some(links_right),
    );
    let chart_h = chart_height_of(&plan, legend_mode);

    let viewport = Viewport {
        width: chart_w,
        height: chart_h,
        label_width: label_w,
        header_height: header_h,
        row_height: plan.row_h,
    };

    let mut layers = Vec::new();
    let mut task_bboxes = Vec::new();

    // Background layer
    layers.push(Layer {
        kind: LayerKind::Background,
        primitives: vec![Primitive::Rect(RectPrim {
            x: label_w,
            y: 0.0,
            width: chart_w - label_w,
            height: header_h,
            fill: ColorId::HeaderBg,
            rx: None,
            semantic: RectSemantic::HeaderBackground,
        })],
    });

    // Group rows: a band across the days. Only a caller's row list has them.
    // In a view the band stops at the view's last day, as the weekend bands
    // do; past it is only the room a mark or a note runs into.
    let band_right = if view_days.is_some() {
        days_right
    } else {
        chart_w
    };
    let group_bands: Vec<Primitive> = plan
        .slots
        .iter()
        .enumerate()
        .filter(|(i, s)| s.task.is_none() && row_in_window(*i, row_window))
        .map(|(_, s)| {
            Primitive::Rect(RectPrim {
                x: label_w,
                y: s.y_top,
                width: band_right - label_w,
                height: s.height,
                fill: ColorId::GroupRow,
                rx: None,
                semantic: RectSemantic::GroupRow,
            })
        })
        .collect();
    if !group_bands.is_empty() {
        layers.push(Layer {
            kind: LayerKind::Background,
            primitives: group_bands,
        });
    }

    // Weekend bands over the rows, over the group bands too so a weekend reads
    // through a group's heading. None unless the caller names weekend days.
    let weekend_bands: Vec<Primitive> = calendar_days(epoch, drawn_days)
        .filter(|d| weekend.contains(d.weekday()))
        .map(|d| {
            Primitive::Rect(RectPrim {
                x: axis.day_x(epoch, d),
                y: header_h,
                width: axis.px_per_day,
                height: plan.rows_height(),
                fill: ColorId::Weekend,
                rx: None,
                semantic: RectSemantic::Weekend,
            })
        })
        .collect();
    if !weekend_bands.is_empty() {
        layers.push(Layer {
            kind: LayerKind::Background,
            primitives: weekend_bands,
        });
    }

    // Grid layer
    let mut grid_prims = Vec::new();
    // The Wasm entry points reject dates without headroom below `NaiveDate::MAX`,
    // but the native entry points have no such guard, so every step here is
    // checked: an overflow stops the grid instead of panicking.
    let grid_line = |x: f64| {
        Primitive::Line(LinePrim {
            x1: x,
            y1: header_h,
            x2: x,
            y2: chart_h,
            stroke: ColorId::Grid,
            stroke_width: 1.0,
            stroke_dash: None,
            semantic: LineSemantic::Grid,
        })
    };
    match scale {
        // A line and its label in turn, as the chart drawn before scales.
        Scale::Week | Scale::Month => {
            for grid_day in grid_days_in(scale, epoch, total_days, drawn_days, options) {
                grid_prims.push(grid_line(axis.day_x(epoch, grid_day)));
                grid_prims.push(Primitive::Text(grid_text_of(
                    &axis, epoch, grid_day, scale, header_h,
                )));
            }
        }
        // The Monday lines, then every day's labels.
        Scale::Day => {
            for grid_day in grid_days_in(scale, epoch, total_days, drawn_days, options) {
                grid_prims.push(grid_line(axis.day_x(epoch, grid_day)));
            }
            grid_prims.extend(
                day_texts(&axis, epoch, drawn_days, header_h, options)
                    .into_iter()
                    .map(Primitive::Text),
            );
        }
    }
    layers.push(Layer {
        kind: LayerKind::Grid,
        primitives: grid_prims,
    });

    // The colours task rows give their bars, as palette entries.
    let row_colors = RowColors::of(rows);

    // Bars layer (row-virtualized when scroll_viewport is set)
    let mut bar_prims = Vec::new();
    let mut note_prims = Vec::new();
    // In the order the tasks came in, as before row lists existed, so the
    // output of a chart without one keeps its order.
    for (task_index, task) in graph.tasks.iter().enumerate() {
        let Some(slot_index) = plan.slot_of_task[task_index] else {
            continue;
        };
        if !row_in_window(slot_index, row_window) {
            continue;
        }
        let y = plan.bar_top(&plan.slots[slot_index]);
        let marks = task_row_of(rows, &plan.slots[slot_index]);
        let placement = Placement::of(task, marks, epoch, view_days);
        let shown = match placement {
            Placement::Shown(shown) => shown,
            // A task wholly outside the view: its mark alone, at the edge it
            // lies past, so the row says where the task is.
            Placement::Before(day) | Placement::After(day) => {
                let cy = y + bar_h / 2.0;
                let mark = outside_mark(&placement, day, &axis, total_days, cy, marks);
                let bbox = overflow_bbox(&mark, y, bar_h);
                let mut children = Vec::new();
                // A hard deadline inside the view still shows, and so does the
                // note of a task that ended before it: a task late against its
                // dates is mostly one whose bar is already behind the view.
                if let Some(m) = marks {
                    let g = MarkGeometry::of(task, m, &axis, epoch, view_days, bar_h);
                    if let Some(dx) = g.diamond_cx {
                        let tier = ProgressTier::from_pct(task.progress_pct.clamp(0, 100));
                        children.push(hard_deadline_prim(dx, cy, tier));
                    }
                    if let (Placement::Before(_), Some(note)) = (&placement, &m.note) {
                        let x = outside_note_x(&mark, &g, note);
                        note_prims.extend(note_with_band(x, cy, note, m.state));
                    }
                }
                children.insert(0, Primitive::Text(mark));
                task_bboxes.push(TaskBBox {
                    task_id: task.id.clone(),
                    row: slot_index as u32,
                    bbox: bbox.clone(),
                    bar_bbox: bbox.clone(),
                });
                bar_prims.push(Primitive::Group(GroupPrim {
                    task_id: Some(task.id.clone()),
                    tooltip: Some(task_tooltip(task)),
                    bbox,
                    children,
                }));
                continue;
            }
        };
        let cut = shown.cut_left || shown.cut_right;
        let x = axis.x(shown.start);
        let w = axis.len((shown.end - shown.start).max(0.0));
        let prog = task.progress();
        let prog_w = if cut {
            // The progress of the whole bar, cut where the view cuts the bar.
            let full_x = axis.x(task.start_days(epoch));
            let full_w = axis.len(task_bar_width_days(task, epoch));
            ((full_x + full_w * prog).min(x + w) - x).max(0.0)
        } else {
            w * prog
        };
        let prog_pct = task.progress_pct.clamp(0, 100);
        let tier = ProgressTier::from_pct(prog_pct);
        let tooltip = task_tooltip(task);
        // A bar the view cuts shows no percent: the label sits by the bar's
        // ends, and one of them is out of the view.
        let row_color = row_colors.of_slot(&plan.slots[slot_index]);
        let percent_labels = if cut
            || (row_color.is_some() && options.row_color_percent == RowColorPercent::Hidden)
        {
            LabelMode::Hidden
        } else {
            percent_labels
        };

        let mut children = Vec::new();
        let marks_geometry =
            marks.map(|m| MarkGeometry::of(task, m, &axis, epoch, view_days, bar_h));

        if let Some(MarkGeometry {
            point_cx: Some(cx), ..
        }) = marks_geometry
        {
            // A task with only a deadline: a dot on its last day, no bar.
            let state = marks.and_then(|m| m.state);
            let d = 2.0 * point_radius(bar_h);
            children.push(Primitive::RoundRect(RoundRectPrim {
                x: cx - d / 2.0,
                y: y + (bar_h - d) / 2.0,
                width: d,
                height: d,
                fill: outline_color(state),
                rx: d / 2.0,
                tier,
                semantic: RoundRectSemantic::Point,
            }));
            // A row's colour fills the dot inside a ring of the outline's.
            if let Some(color) = row_color {
                let inner = (d - 2.0 * ROW_COLOR_RING_PX).max(0.0);
                children.push(Primitive::RoundRect(RoundRectPrim {
                    x: cx - inner / 2.0,
                    y: y + (bar_h - inner) / 2.0,
                    width: inner,
                    height: inner,
                    fill: color,
                    rx: inner / 2.0,
                    tier,
                    semantic: RoundRectSemantic::Point,
                }));
            }
        } else if is_zero_duration(task) {
            let cx = x;
            let cy = y + bar_h / 2.0;
            let half = bar_h / 2.0;
            children.push(Primitive::Polygon(PolygonPrim {
                points: vec![
                    (cx, cy - half),
                    (cx + half, cy),
                    (cx, cy + half),
                    (cx - half, cy),
                ],
                // A row's colour fills the diamond and outlines it in the
                // state's colour, so a pale colour keeps its shape.
                fill: row_color.unwrap_or(tier_fill_color(tier)),
                stroke: match row_color {
                    Some(_) => outline_color(marks.and_then(|m| m.state)),
                    None => ColorId::BarBg,
                },
                stroke_width: 1.0,
                tier,
                semantic: match row_color {
                    Some(_) => PolygonSemantic::ColoredMilestone,
                    None => PolygonSemantic::Milestone,
                },
            }));
            if percent_labels == LabelMode::Shown {
                let label = percent_label(task, epoch, &axis, bar_h);
                children.push(Primitive::Text(TextPrim {
                    x: label.x,
                    y: cy,
                    content: label.content,
                    fill: Some(label.fill),
                    font_size: Some(PROGRESS_LABEL_FONT_PX),
                    font_weight: Some(PROGRESS_LABEL_FONT_WEIGHT),
                    anchor: label.anchor,
                    baseline: TextBaseline::Middle,
                    semantic: TextSemantic::ProgressPercent,
                }));
            }
        } else {
            if let (true, Some(color)) = (w > 0.0, row_color) {
                let state = marks.and_then(|m| m.state);
                children.extend(colored_bar(ColoredBar {
                    x,
                    y,
                    w,
                    prog_w,
                    bar_h,
                    slot_bottom: plan.slots[slot_index].y_bottom(),
                    color,
                    state,
                    tier,
                    progress: options.row_color_progress,
                }));
            } else if w > 0.0 {
                let state = marks.and_then(|m| m.state);
                children.push(Primitive::Rect(RectPrim {
                    x,
                    y,
                    width: w,
                    height: bar_h,
                    fill: bar_fill_color(state),
                    rx: Some(BAR_CORNER_RADIUS_PX),
                    semantic: RectSemantic::BarBackground,
                }));
                if prog_w > 0.0 {
                    children.push(Primitive::RoundRect(RoundRectPrim {
                        x,
                        y,
                        width: prog_w,
                        height: bar_h,
                        fill: tier_fill_color(tier),
                        rx: BAR_CORNER_RADIUS_PX,
                        tier,
                        semantic: RoundRectSemantic::BarProgress,
                    }));
                }
                // A state, given at all, outlines the bar in its colour.
                if state.is_some() {
                    children.push(Primitive::Path(PathPrim {
                        d: rounded_rect_path(x, y, w, bar_h, BAR_CORNER_RADIUS_PX),
                        stroke: outline_color(state),
                        stroke_width: 1.0,
                        semantic: PathSemantic::BarOutline,
                    }));
                }
            }
            // The edges a view cuts: the day the bar runs on to, inside the edge.
            let cy = y + bar_h / 2.0;
            if shown.cut_left {
                let mark = Placement::Before(task.start);
                children.extend(overflow_mark_with_band(overflow_mark(
                    &mark, task.start, &axis, total_days, cy,
                )));
            }
            if shown.cut_right {
                let last = last_day(task, epoch);
                let mark = Placement::After(last);
                children.extend(overflow_mark_with_band(overflow_mark(
                    &mark, last, &axis, total_days, cy,
                )));
            }
            if percent_labels == LabelMode::Shown {
                let mut label = percent_label(task, epoch, &axis, bar_h);
                // Inside a coloured bar the label reads over a halo, whatever
                // the colour; beside it the label is on the chart's ground.
                let semantic = match (row_color, label.anchor) {
                    (Some(_), Some(TextAnchor::Middle)) => {
                        label.fill = ColorId::ColoredBarText;
                        TextSemantic::ColoredBarPercent
                    }
                    _ => TextSemantic::ProgressPercent,
                };
                children.push(Primitive::Text(TextPrim {
                    x: label.x,
                    y: y + bar_h / 2.0,
                    content: label.content,
                    fill: Some(label.fill),
                    font_size: Some(PROGRESS_LABEL_FONT_PX),
                    font_weight: Some(PROGRESS_LABEL_FONT_WEIGHT),
                    anchor: label.anchor,
                    baseline: TextBaseline::Middle,
                    semantic,
                }));
            }
        }

        // The marks a task row adds after the bar: the hard deadline's diamond,
        // the line from a point to it, and the note.
        if let (Some(m), Some(g)) = (marks, marks_geometry) {
            let cy = y + bar_h / 2.0;
            if let (Some(px), Some(dx)) = (g.point_cx, g.diamond_cx) {
                if dx > px {
                    children.push(Primitive::Line(LinePrim {
                        x1: px,
                        y1: cy,
                        x2: dx,
                        y2: cy,
                        stroke: outline_color(m.state),
                        stroke_width: 1.0,
                        stroke_dash: None,
                        semantic: LineSemantic::DeadlineLink,
                    }));
                }
            }
            if let Some(dx) = g.diamond_cx {
                children.push(hard_deadline_prim(dx, cy, tier));
            }
            if let Some(note) = &m.note {
                // The note goes on its own layer over the today line, with a
                // band of the ground's colour under it; where it sits is the
                // same as before.
                note_prims.extend(note_with_band(g.note_x, cy, note, m.state));
            }
        }

        // The left of what the row draws: a milestone's diamond reaches half a
        // bar left of its day.
        let shape_left = if is_zero_duration(task) {
            x - bar_h / 2.0
        } else {
            x
        };
        // Without the title column the row has nothing left of the shape to
        // hit, so the hit area starts where the shape does. With it, the area
        // starts left of the title, which is left of any shape.
        let hit_left = match options.row_labels {
            LabelMode::Shown => {
                let display_title =
                    truncate_to_width(&task.title, DEFAULT_FONT_SIZE_PX, ROW_LABEL_MAX_W_PX);
                let label_x = LABEL_W - LABEL_GAP_PX;
                children.push(Primitive::Text(TextPrim {
                    x: label_x,
                    y: y + bar_h / 2.0,
                    content: display_title,
                    fill: None,
                    font_size: None,
                    font_weight: None,
                    anchor: Some(TextAnchor::End),
                    baseline: TextBaseline::Middle,
                    semantic: TextSemantic::RowLabel,
                }));
                (label_x - LABEL_HIT_W).min(shape_left)
            }
            LabelMode::Hidden => shape_left,
        };

        let bar_bbox = BBox {
            x,
            y,
            width: w.max(bar_h),
            height: bar_h,
        };
        let group_bbox = BBox {
            x: hit_left,
            y,
            width: x + w.max(bar_h) - hit_left,
            height: bar_h,
        };
        task_bboxes.push(TaskBBox {
            task_id: task.id.clone(),
            row: slot_index as u32,
            bbox: group_bbox.clone(),
            bar_bbox,
        });

        bar_prims.push(Primitive::Group(GroupPrim {
            task_id: Some(task.id.clone()),
            tooltip: Some(tooltip),
            bbox: group_bbox,
            children,
        }));
    }
    layers.push(Layer {
        kind: LayerKind::Bars,
        primitives: bar_prims,
    });

    // Dependencies layer
    // Whether a styled edge drawn at full strength is drawn: a highlighted
    // edge, or any styled edge the weighting leaves opaque. Read off every
    // styled edge the filter draws, before the row window cuts them, so
    // scrolling does not change which layer a faint plain edge is on.
    let opaque_styled = graph.deps.iter().zip(&styled_links).any(|(dep, link)| {
        edge_style.draws(dep)
            && link.as_ref().is_some_and(|link| {
                link.path
                    .as_path()
                    .is_some_and(|path| !path.semantic.is_faint_edge())
            })
    });
    let DependencyLayers {
        plain: dep_prims,
        plain_barless_end,
        links: link_prims,
        link_heads,
        labels: link_labels,
    } = dependency_layers(
        &link_ctx,
        &graph.deps,
        rows,
        styled_links,
        &task_map,
        &row_map,
        edge_style,
    );
    note_prims.extend(link_labels);
    // A faint plain edge goes under every opaque edge (docs/design/dep-routing.md,
    // 3.4): the plain edges are drawn over the bars and the styled ones under
    // them, so with an opaque styled edge to draw over, the faint plain edges
    // move to the front of the styled edges' layer. An edge into a task
    // without a bar (a milestone's diamond, a `point` row's dot), plain or
    // styled, would have its head hidden under the mark there: its line goes
    // where the edge goes, and its head (the last short run and the arrow) is
    // drawn over the bars. There the faint heads come first, then the opaque
    // heads, then the opaque plain edges, so nothing faint is drawn over
    // anything opaque.
    let mut faint_plain = Vec::new();
    let mut faint_heads = Vec::new();
    let mut kept = Vec::new();
    for (prim, end) in dep_prims.into_iter().zip(plain_barless_end) {
        let faint = matches!(&prim, Primitive::Path(path) if path.semantic.is_faint_edge());
        if !(opaque_styled && faint) {
            kept.push(prim);
            continue;
        }
        match (end, &prim) {
            (Some(end), Primitive::Path(path)) => {
                faint_plain.push(cut_path(PathPrim {
                    d: end.line_d(),
                    ..path.clone()
                }));
                faint_heads.push(cut_path(PathPrim {
                    d: end.head_d(),
                    ..path.clone()
                }));
            }
            _ => faint_plain.push(prim),
        }
    }
    let (faint_link_heads, opaque_link_heads): (Vec<Primitive>, Vec<Primitive>) =
        link_heads.into_iter().partition(|p| {
            p.as_path()
                .is_some_and(|path| path.semantic.is_faint_edge())
        });
    let dep_prims: Vec<Primitive> = faint_heads
        .into_iter()
        .chain(faint_link_heads)
        .chain(opaque_link_heads)
        .chain(kept)
        .collect();
    let link_prims: Vec<Primitive> = faint_plain.into_iter().chain(link_prims).collect();
    layers.push(Layer {
        kind: LayerKind::Dependencies,
        primitives: dep_prims,
    });
    // The styled edges run under the bars and over the group bands. No styled
    // edge, no layer: a chart without one is the chart drawn before them.
    if !link_prims.is_empty() {
        let at = layers
            .iter()
            .position(|l| l.kind == LayerKind::Bars)
            .unwrap_or(layers.len());
        layers.insert(
            at,
            Layer {
                kind: LayerKind::DependencyLinks,
                primitives: link_prims,
            },
        );
    }
    // The notes of styled edges, right of the blocked bar after its own note.
    // Only the drawn edges' notes are drawn (docs/design/dep-routing.md, 3.8);
    // the chart's width reads every note, so it does not change with the filter.
    let drawn_deps: Vec<GanttDep> = graph
        .deps
        .iter()
        .filter(|dep| edge_style.draws(dep))
        .cloned()
        .collect();
    for n in dep_notes(
        &graph.tasks,
        &drawn_deps,
        rows,
        epoch,
        &axis,
        view_days,
        bar_h,
    ) {
        let Some(&slot) = row_map.get(n.task_id) else {
            continue;
        };
        if !row_in_window(slot, row_window) {
            continue;
        }
        let cy = plan.bar_top(&plan.slots[slot]) + bar_h / 2.0;
        note_prims.extend(colored_note_with_band(
            n.x,
            cy,
            n.text,
            None,
            dep_color(n.state),
        ));
    }

    // Today marker. A view shows `from` through `to`, so its today is read by
    // the date: the x of the day right after `to` is the view's right edge,
    // and a test on the x would draw that day's today there. A today the chart
    // does not show draws no line, and the progress line, which reads this x,
    // falls back to its form for a chart without today. A chart without a view
    // keeps the test on the x it was pinned with.
    let today_x = today.and_then(|today| {
        let x = axis.day_x(epoch, today);
        let shown = match options.view {
            Some(view) => view.from <= today && today <= view.to,
            None => x >= label_w && x <= chart_w,
        };
        shown.then_some(x)
    });
    if let Some(x) = today_x {
        layers.push(Layer {
            kind: LayerKind::TodayMarker,
            primitives: vec![Primitive::Line(LinePrim {
                x1: x,
                y1: 0.0,
                x2: x,
                y2: chart_h,
                stroke: ColorId::Today,
                stroke_width: 2.0,
                stroke_dash: Some("4,3".to_string()),
                semantic: LineSemantic::TodayMarker,
            })],
        });
    }

    // Notes over the today line and the grid. No note, no layer: a chart
    // without notes is the chart drawn before them.
    if !note_prims.is_empty() {
        layers.push(Layer {
            kind: LayerKind::Notes,
            primitives: note_prims,
        });
    }

    // Progress line layer — delegates geometry to progress_line().
    // The tasks come in input order but the line runs top to bottom, so the
    // points follow the rows. Otherwise a dependency that reorders rows makes
    // the line run backwards, and the today anchors grow from a row in the
    // middle. A group row has no task and adds no point.
    let prog_input: Vec<(f64, f64, f64, f64, f64)> = plan
        .slots
        .iter()
        .filter_map(|slot| {
            let t = &graph.tasks[slot.task?];
            Some((
                axis.x(t.start_days(epoch)),
                axis.x(t.end_days(epoch)),
                slot.y_top,
                slot.y_bottom(),
                t.progress(),
            ))
        })
        .collect();

    match options.progress_line {
        ProgressLineMode::Hidden => {}
        ProgressLineMode::ByRow => {
            // Without a today line on the chart there is nothing to measure
            // against, so no line.
            if let Some(today_x) = today_x {
                let line = by_row_progress_line(graph, rows, &plan, &axis, epoch, today_x);
                let in_view = |x: f64| match view_days {
                    Some(_) => x.clamp(label_w, days_right),
                    None => x,
                };
                let pts: Vec<(f64, f64)> = line.iter().map(|&(x, y)| (in_view(x), y)).collect();
                if pts.len() >= 2 {
                    let mut primitives = vec![Primitive::Polyline(PolylinePrim {
                        points: pts.clone(),
                        stroke: ColorId::ProgressLine,
                        stroke_width: BY_ROW_LINE_STROKE_W,
                        stroke_dash: None,
                        semantic: PolylineSemantic::ProgressStatusLine,
                    })];
                    // A dot at each bend off the today line.
                    let r = BY_ROW_POINT_RADIUS_PX;
                    primitives.extend(pts.iter().filter(|p| p.0 != today_x).map(|&(x, y)| {
                        Primitive::RoundRect(RoundRectPrim {
                            x: x - r,
                            y: y - r,
                            width: 2.0 * r,
                            height: 2.0 * r,
                            fill: ColorId::ProgressLine,
                            rx: r,
                            tier: ProgressTier::Low,
                            semantic: RoundRectSemantic::ProgressPoint,
                        })
                    }));
                    layers.push(Layer {
                        kind: LayerKind::ProgressLine,
                        primitives,
                    });
                }
            }
        }
        ProgressLineMode::Shown => {
            let mut pts = progress_line(&prog_input, today_x);
            if view_days.is_some() {
                for p in &mut pts {
                    p.0 = p.0.clamp(label_w, days_right);
                }
            }
            if pts.len() >= 2 {
                layers.push(Layer {
                    kind: LayerKind::ProgressLine,
                    primitives: vec![Primitive::Polyline(PolylinePrim {
                        points: pts,
                        stroke: ColorId::Progress,
                        stroke_width: PROGRESS_LINE_STROKE_W,
                        stroke_dash: Some(PROGRESS_LINE_DASH.to_string()),
                        semantic: PolylineSemantic::ProgressStatusLine,
                    })],
                });
            }
        }
    }

    if let Some(legend) = &legend {
        layers.push(legend_layer(chart_h, legend, label_w));
    }

    let primitive_count = layers
        .iter()
        .map(|l| count_primitive_vec(&l.primitives))
        .sum();

    DisplayList {
        viewport,
        palette: row_colors.palette(),
        layers,
        metadata: ChartMetadata {
            title: "Gantt chart".to_string(),
            description: "Task schedule with progress bars and dependency arrows".to_string(),
            task_bboxes,
            primitive_count,
            element_count_estimate: primitive_count,
        },
    }
}

fn format_date(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn task_bar_width_days(task: &GanttTask, epoch: NaiveDate) -> f64 {
    (task.end_days(epoch) - task.start_days(epoch)).max(0.0)
}

/// A task with no width is drawn as a diamond. That covers `end == start`, and
/// also `end < start`: `end_days` cuts the latter to `start`, so without this it
/// would have no bar at all and could not be seen or clicked.
fn is_zero_duration(task: &GanttTask) -> bool {
    task.end.is_some_and(|end| end <= task.start)
}

fn total_days_of(tasks: &[GanttTask], epoch: NaiveDate) -> i64 {
    tasks
        .iter()
        .map(|t| t.end_days(epoch))
        .fold(0.0_f64, f64::max)
        .ceil() as i64
}

/// The height the chart is drawn at: its header, its rows, and below them the
/// legend (when shown) and the bottom padding. For a chart without a row list
/// this is `chart_height_with(tasks.len(), legend)`.
pub(crate) fn chart_height_of(plan: &RowPlan, legend: LegendMode) -> f64 {
    plan.header_h + plan.rows_height() + chart_chrome_h(legend) - HEADER_H
}

/// The width the chart is drawn at. Drawing and the canvas size guard
/// (`render::canvas_graph_limit_error`) both read this, so the guard cannot
/// accept a chart wider than the one that is drawn.
///
/// The chart is as wide as its days, held up by what it puts to the right of
/// them: the right edge of the labels that run on past a bar's end
/// (design/legend-opt-out.md, 4.7), and, for a chart with a legend, the
/// legend's right edge, so the legend does not run past the viewBox. A chart
/// without a legend has no legend edge to hold up. Every task counts, not only
/// the rows in the window, or the width would change as the chart scrolls.
pub(crate) fn chart_width_for(
    tasks: &[GanttTask],
    deps: &[GanttDep],
    rows: Option<&[GanttRow]>,
    epoch: NaiveDate,
    options: &ChartOptions,
) -> f64 {
    chart_width_with(tasks, deps, rows, epoch, options, None)
}

/// `chart_width_for`, with the right edge of the styled edges when the caller
/// has built them already (`links_right`); `None` builds them here.
fn chart_width_with(
    tasks: &[GanttTask],
    deps: &[GanttDep],
    rows: Option<&[GanttRow]>,
    epoch: NaiveDate,
    options: &ChartOptions,
    links_right: Option<f64>,
) -> f64 {
    let epoch = chart_epoch(epoch, deps, options);
    let axis = XAxis::of(options);
    let label_w = axis.label_w;
    let total_days = chart_days(tasks, deps, rows, epoch, options);
    let view_days = options.view.map(|_| total_days);
    // A chart that draws a column for every day (the `Day` scale, or weekend
    // bands) holds up the column of a milestone on its last day as well.
    let column_days = if options.scale == Scale::Day || options.weekend.0 != 0 {
        chart_drawn_days(tasks, epoch, total_days, options)
    } else {
        total_days
    };
    let days_w = chart_width_with_label(column_days as f64, label_w, axis.px_per_day);
    let legend_edge = match options.legend {
        LegendMode::Shown => {
            label_w + LEGEND_LEFT_PAD_PX + legend_layout().width + CHART_RIGHT_PADDING_PX
        }
        LegendMode::Hidden => 0.0,
    };
    // A milestone's diamond reaches half a bar past its day. The right padding
    // holds that for the default bar, not for a much taller one.
    let bar_h = options.bar_height.unwrap_or(BAR_H);
    // Only a milestone the view shows draws its diamond.
    let diamond_edge = tasks
        .iter()
        .filter(|t| is_zero_duration(t))
        .filter(|t| {
            matches!(
                Placement::of(t, None, epoch, view_days),
                Placement::Shown(_)
            )
        })
        .map(|t| axis.x(t.start_days(epoch)) + bar_h / 2.0)
        .fold(0.0, f64::max);
    days_w
        .max(legend_edge)
        .max(diamond_edge)
        .max(labels_right_edge(
            &without_hidden_percent(whole_in_view(tasks, epoch, view_days), rows, options),
            epoch,
            total_days,
            &axis,
            options,
        ))
        .max(marks_right_edge(
            tasks, rows, epoch, &axis, view_days, bar_h,
        ))
        .max(dep_notes_right_edge(
            tasks,
            deps,
            rows,
            epoch,
            &axis,
            view_days,
            bar_h,
            options,
            total_days,
            links_right,
        ))
}

/// The colour a styled edge and its note are drawn in.
fn dep_color(state: Option<DepState>) -> ColorId {
    match state {
        None | Some(DepState::Normal) => ColorId::Dep,
        Some(DepState::Done) => ColorId::DepDone,
        Some(DepState::Delayed) => ColorId::DepDelayed,
    }
}

/// A styled edge's note, where it starts.
struct DepNote<'a> {
    task_id: &'a str,
    x: f64,
    text: &'a str,
    state: Option<DepState>,
}

/// Where the notes of styled edges go: right of the blocked bar, after the
/// row's own note (and its diamond), one after another for a bar several
/// edges block, so no two notes run over each other. Only a blocked task the
/// chart shows gets its edges' notes. Drawing and the chart's width both read
/// this, so the width cannot disagree with what is drawn.
fn dep_notes<'a>(
    tasks: &'a [GanttTask],
    deps: &'a [GanttDep],
    rows: Option<&'a [GanttRow]>,
    epoch: NaiveDate,
    axis: &XAxis,
    view_days: Option<i64>,
    bar_h: f64,
) -> Vec<DepNote<'a>> {
    let mut by_id: HashMap<&str, &GanttTask> = HashMap::new();
    for t in tasks {
        by_id.entry(t.id.as_str()).or_insert(t);
    }
    let mut row_of: HashMap<&str, &TaskRow> = HashMap::new();
    for r in rows.unwrap_or(&[]) {
        if let GanttRow::Task(row) = r {
            row_of.entry(row.task_id.as_str()).or_insert(row);
        }
    }
    let mut next_x: HashMap<&str, f64> = HashMap::new();
    let mut out = Vec::new();
    for dep in deps {
        let (Some(text), true) = (dep.note.as_deref(), dep.blocked_at.is_none()) else {
            continue;
        };
        let id = dep.blocked_task_id.as_str();
        let Some(task) = by_id.get(id) else {
            continue;
        };
        let row = row_of.get(id).copied();
        if !matches!(
            Placement::of(task, row, epoch, view_days),
            Placement::Shown(_)
        ) {
            continue;
        }
        let geometry = row.map(|row| {
            (
                row,
                MarkGeometry::of(task, row, axis, epoch, view_days, bar_h),
            )
        });
        let start = *next_x.entry(id).or_insert_with(|| match &geometry {
            Some((row, g)) => match row.note.as_deref() {
                Some(n) => {
                    text_right_edge(g.note_x, None, n, GRID_LABEL_FONT_PX, None) + NOTE_GAP_PX
                }
                None => g.note_x,
            },
            None => {
                let right = if is_zero_duration(task) {
                    axis.x(task.start_days(epoch)) + bar_h / 2.0
                } else {
                    axis.x(task.end_days(epoch))
                };
                right + NOTE_GAP_PX
            }
        });
        // The row's own note avoided the diamond by its own width only. The
        // edge's note avoids it by its own, once: past the diamond, it stays.
        let x = match &geometry {
            Some((_, g)) => note_x_from(start, Some(text), g.diamond_cx, g.point_cx),
            None => start,
        };
        next_x.insert(
            id,
            text_right_edge(x, None, text, GRID_LABEL_FONT_PX, None) + NOTE_GAP_PX,
        );
        out.push(DepNote {
            task_id: id,
            x,
            text,
            state: dep.state,
        });
    }
    out
}

/// The task of each id and the slot it is drawn on. First occurrence wins for
/// a repeated id, the same rule `layout::assign_rows` uses to place the
/// dependency edges. `collect()` into a map keeps the last one, which would
/// draw an arrow from a different bar than the row it was laid out for.
fn task_maps<'a>(
    tasks: &'a [GanttTask],
    plan: &RowPlan,
) -> (HashMap<&'a str, &'a GanttTask>, HashMap<&'a str, usize>) {
    let mut row_map: HashMap<&str, usize> = HashMap::new();
    for (i, t) in tasks.iter().enumerate() {
        if let Some(slot) = plan.slot_of_task[i] {
            row_map.entry(t.id.as_str()).or_insert(slot);
        }
    }
    let mut task_map: HashMap<&str, &GanttTask> = HashMap::new();
    for t in tasks {
        task_map.entry(t.id.as_str()).or_insert(t);
    }
    (task_map, row_map)
}

/// The furthest right the notes of styled edges, and their routes, arrow
/// heads and labels, reach, with the right padding past them. The routes are
/// the ones drawn (`styled_link`), every edge and not only those in the row
/// window, so the width does not change as the chart scrolls.
#[allow(clippy::too_many_arguments)]
fn dep_notes_right_edge(
    tasks: &[GanttTask],
    deps: &[GanttDep],
    rows: Option<&[GanttRow]>,
    epoch: NaiveDate,
    axis: &XAxis,
    view_days: Option<i64>,
    bar_h: f64,
    options: &ChartOptions,
    total_days: i64,
    links_right: Option<f64>,
) -> f64 {
    let notes = dep_notes(tasks, deps, rows, epoch, axis, view_days, bar_h)
        .iter()
        .map(|n| text_right_edge(n.x, None, n.text, GRID_LABEL_FONT_PX, None))
        .fold(0.0, f64::max);
    let links = if let Some(right) = links_right {
        right
    } else if deps.iter().any(GanttDep::is_styled) {
        let plan = RowPlan::new(tasks, deps, rows, options);
        let (task_map, row_map) = task_maps(tasks, &plan);
        let ctx = LinkContext {
            plan: &plan,
            axis,
            epoch,
            bar_h: plan.bar_h,
            view_days,
            days_right: axis.x(total_days as f64),
            row_window: None,
            rows,
        };
        deps.iter()
            .filter(|d| d.is_styled())
            .filter_map(|d| styled_link(&ctx, d, Emphasis::Plain, &task_map, &row_map))
            .map(|link| link.right)
            .fold(0.0, f64::max)
    } else {
        0.0
    };
    let edge = notes.max(links);
    if edge > 0.0 {
        edge + CHART_RIGHT_PADDING_PX
    } else {
        0.0
    }
}

/// The edges of a chart: the plain edges, the styled edges' paths and their
/// labels. Only these change with the highlighted task; every other layer is
/// built the same with or without one, so a highlight can be redrawn by
/// rebuilding these alone (docs/design/dep-routing.md, 3.5).
struct DependencyLayers {
    plain: Vec<Primitive>,
    /// For each plain edge, its end when the blocked task has no bar (a
    /// milestone's diamond or a `point` row's dot, drawn over its arrow head);
    /// `None` for an edge into a bar.
    plain_barless_end: Vec<Option<PlainEnd>>,
    links: Vec<Primitive>,
    /// The heads of the styled edges into tasks without a bar, cut off their
    /// lines (`bundle_links`), faint ones first.
    link_heads: Vec<Primitive>,
    labels: Vec<Primitive>,
}

/// The end of a plain edge into a task without a bar, so the edge can be split
/// into its line and its head (docs/design/dep-routing.md, 3.4): `prefix` is
/// the path up to the start of the last straight run, which runs right from
/// `run_x` to the tip at `(end_x, end_y)`.
#[derive(Debug, Clone)]
struct PlainEnd {
    prefix: String,
    run_x: f64,
    end_x: f64,
    end_y: f64,
}

impl PlainEnd {
    /// Where the line stops and the head starts: an arrow head back from the
    /// tip, or the start of the last run if that is nearer.
    fn cut_x(&self) -> f64 {
        // A plain edge always runs right into its tip
        head_cut(self.run_x, self.end_x, true)
    }

    /// The line without its head, ending where the head starts.
    fn line_d(&self) -> String {
        format!("{} L {} {}", self.prefix, self.cut_x(), self.end_y)
    }

    /// The head: the last short run from where the line stops, and the arrow.
    /// The two meet end to end, so nothing is drawn twice.
    fn head_d(&self) -> String {
        let (end_x, end_y) = (self.end_x, self.end_y);
        format!(
            "M {} {end_y} L {end_x} {end_y} m -{ARROW_HEAD} -{ARROW_HEAD} l {ARROW_HEAD} {ARROW_HEAD} l -{ARROW_HEAD} {ARROW_HEAD}",
            self.cut_x()
        )
    }
}

/// What decides which edges are drawn and how strong: the highlighted task
/// (one the chart has), the weighting and the filter.
#[derive(Clone, Copy)]
struct EdgeStyle<'a> {
    highlight: Option<&'a str>,
    emphasis: DepEmphasis,
    filter: DepFilter,
}

impl EdgeStyle<'_> {
    /// Whether the filter draws `dep` (docs/design/dep-routing.md, 3.8).
    fn draws(&self, dep: &GanttDep) -> bool {
        match self.filter {
            DepFilter::All => true,
            DepFilter::Delayed => dep.state == Some(DepState::Delayed),
            DepFilter::Selected => self
                .highlight
                .is_some_and(|id| dep.blocker_task_id == id || dep.blocked_task_id == id),
        }
    }
}

fn dependency_layers(
    ctx: &LinkContext,
    deps: &[GanttDep],
    rows: Option<&[GanttRow]>,
    styled_links: Vec<Option<StyledLink>>,
    task_map: &HashMap<&str, &GanttTask>,
    row_map: &HashMap<&str, usize>,
    style: EdgeStyle,
) -> DependencyLayers {
    let LinkContext {
        plan,
        axis,
        epoch,
        bar_h,
        view_days,
        days_right,
        row_window,
        ..
    } = *ctx;
    let label_w = axis.label_w;
    let mut dep_prims = Vec::new();
    let mut links = Vec::new();
    let mut labels = Vec::new();
    for (dep, styled) in deps.iter().zip(styled_links) {
        if !style.draws(dep) {
            continue;
        }
        let emphasis = Emphasis::of(dep, style);
        if dep.is_styled() {
            // Built once by the caller with this emphasis (`build_display_list_with_rows`)
            if let Some(mut link) = styled {
                if link.visible {
                    labels.append(&mut link.labels);
                }
                links.push(link);
            }
            continue;
        }
        let Some(from_t) = task_map.get(dep.blocker_task_id.as_str()) else {
            continue;
        };
        let Some(to_t) = task_map.get(dep.blocked_task_id.as_str()) else {
            continue;
        };
        let Some(from_r) = row_map.get(dep.blocker_task_id.as_str()) else {
            continue;
        };
        let Some(to_r) = row_map.get(dep.blocked_task_id.as_str()) else {
            continue;
        };
        let (from_r, to_r) = (*from_r, *to_r);
        if !dep_incident_to_window(from_r, to_r, row_window) {
            continue;
        }

        let from_x = axis.x(from_t.start_days(epoch));
        let from_w = axis.len(task_bar_width_days(from_t, epoch));
        let to_x = axis.x(to_t.start_days(epoch));

        if view_days.is_some() {
            let in_view = |x: f64| x >= label_w && x <= days_right;
            if !in_view(from_x + from_w / 2.0) || !in_view(to_x) {
                continue;
            }
        }

        let mut start_x = from_x + from_w / 2.0;
        while to_x < start_x + ROW_PADDING && start_x > from_x + ROW_PADDING {
            start_x -= DEP_BACKOFF_STEP_PX;
        }
        start_x -= DEP_BACKOFF_STEP_PX;

        let (from_slot, to_slot) = (&plan.slots[from_r], &plan.slots[to_r]);
        let start_y = plan.bar_top(from_slot) + bar_h;
        let end_x = to_x - ARROW_LEAD;
        let end_y = to_slot.y_top + to_slot.height / 2.0;

        let from_is_below_to = from_r > to_r;
        let mut curve = ARROW_CURVE;
        let clockwise = if from_is_below_to { 1 } else { 0 };
        let mut curve_y = if from_is_below_to { -curve } else { curve };

        let path = if to_x <= from_x + ROW_PADDING {
            let mut down_1 = ROW_PADDING / 2.0 - curve;
            if down_1 < 0.0 {
                down_1 = 0.0;
                curve = ROW_PADDING / 2.0;
                curve_y = if from_is_below_to { -curve } else { curve };
            }
            let down_2 = end_y - curve_y;
            // The detour runs `ROW_PADDING` left of the blocked bar and turns a
            // curve further left. A bar on the first day of a chart without the
            // title column starts half a bar from the left edge, so the detour
            // is held inside the chart: it turns no further left than x = 0, and
            // the head, which opens `ARROW_HEAD` back from its tip, ends no
            // further left than the turn. A chart whose detour fits is drawn as
            // it was.
            let left = (to_x - ROW_PADDING).max(curve.max(ARROW_HEAD));
            let end_x = end_x.max(left);
            let neg_curve = -curve;
            (
                format!(
                    "M {start_x} {start_y} v {down_1} a {curve} {curve} 0 0 1 {neg_curve} {curve} H {left} a {curve} {curve} 0 0 {clockwise} {neg_curve} {curve_y} V {down_2} a {curve} {curve} 0 0 {clockwise} {curve} {curve_y}"
                ),
                // After the last turn the route runs right from `left`.
                left,
                end_x,
            )
        } else {
            if end_x < start_x + curve {
                curve = end_x - start_x;
            }
            let offset = if from_is_below_to {
                end_y + curve
            } else {
                end_y - curve
            };
            (
                format!(
                    "M {start_x} {start_y} V {offset} a {curve} {curve} 0 0 {clockwise} {curve} {curve_y}"
                ),
                start_x + curve,
                end_x,
            )
        };
        let (prefix, run_x, end_x) = path;
        let path = format!(
            "{prefix} L {end_x} {end_y} m -{ARROW_HEAD} -{ARROW_HEAD} l {ARROW_HEAD} {ARROW_HEAD} l -{ARROW_HEAD} {ARROW_HEAD}"
        );
        // A milestone (a diamond) or a `point` row (a dot) has no bar: the
        // mark is drawn over the edge's head.
        let barless = is_zero_duration(to_t)
            || task_row_of(rows, to_slot).is_some_and(|row| row.shape == BarShape::Point);
        let end = barless.then_some(PlainEnd {
            prefix,
            run_x,
            end_x,
            end_y,
        });

        dep_prims.push((
            Primitive::Path(PathPrim {
                d: path,
                stroke: ColorId::Dep,
                stroke_width: emphasis.width(),
                semantic: emphasis.semantic(false),
            }),
            end,
        ));
    }
    // Faint plain edges under the rest.
    dep_prims
        .sort_by_key(|(p, _)| !matches!(p, Primitive::Path(path) if path.semantic.is_faint_edge()));
    let (dep_prims, plain_barless_end): (Vec<Primitive>, Vec<Option<PlainEnd>>) =
        dep_prims.into_iter().unzip();
    let (link_lines, link_heads) = bundle_links(links);
    DependencyLayers {
        plain: dep_prims,
        plain_barless_end,
        links: link_lines,
        link_heads,
        labels,
    }
}

/// What a styled edge draws.
struct StyledLink {
    /// The route and its arrow head; for an edge into a task without a bar,
    /// the route's line alone, its head cut off into `head`.
    path: Primitive,
    /// The head of an edge into a task without a bar (the last short run and
    /// the arrow), drawn over the bars (docs/design/dep-routing.md, 3.4).
    head: Option<Primitive>,
    labels: Vec<Primitive>,
    /// The furthest right the route, its arrow head and its labels reach.
    right: f64,
    /// The trunk and branch of a route that goes down (or up) from its
    /// blocker, straight right into the blocked bar or round its row's border
    /// back to the bar's head; `None` for every other shape, which is drawn on
    /// its own (docs/design/dep-routing.md, 3.1 and 3.6).
    branch: Option<LinkBranch>,
    /// Whether the edge touches the row window. Every edge places the trunks
    /// (so a trunk keeps its x as the chart scrolls); only these are drawn.
    visible: bool,
}

/// Where a styled edge leaves its blocker, for bundling: the blocker's slot,
/// and for a row point the bits of its x.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TrunkFrom {
    Bar(usize),
    Point(usize, u64),
}

/// A route of the form trunk-then-branch: down (or up) from `(x, y)` to `ey`,
/// then right to `ex`; or, for a blocked bar that starts before the trunk,
/// down (or up) to the blocked row's near border, back left along it, and into
/// the bar's head at `(ex, ey)`.
#[derive(Debug, Clone, Copy)]
struct LinkBranch {
    from: TrunkFrom,
    x: f64,
    y: f64,
    ey: f64,
    ex: f64,
    /// For a route round the row's border: the border's y and the x the
    /// route turns back at, left of the blocked bar.
    turn: Option<(f64, f64)>,
    /// How far the trunk may move from `x` and stay on the blocker: a bar's
    /// trunk moves left inside the bar, a point's right inside its day.
    min_x: f64,
    max_x: f64,
    /// Whether the blocked task has no bar, so the branch's head is drawn
    /// over the bars (docs/design/dep-routing.md, 3.4).
    barless: bool,
}

/// What every styled edge reads off the chart.
#[derive(Clone, Copy)]
struct LinkContext<'a> {
    plan: &'a RowPlan,
    axis: &'a XAxis,
    epoch: NaiveDate,
    bar_h: f64,
    view_days: Option<i64>,
    days_right: f64,
    row_window: Option<(usize, usize)>,
    /// The rows as given, to read a row's shape (a `point` row has no bar).
    rows: Option<&'a [GanttRow]>,
}

/// An end of a styled edge, as the chart draws it.
enum LinkEnd {
    /// A task's bar: its slot, its left and right, and the top of the bar.
    /// `barless` for a task drawn without a bar (a milestone's diamond, a
    /// `point` row's dot), whose mark is drawn over the edge's head.
    Bar {
        slot: usize,
        left: f64,
        right: f64,
        top: f64,
        barless: bool,
    },
    /// A point on a row: a stand-in for a task in a collapsed group.
    Point {
        slot: usize,
        x: f64,
        label: Option<String>,
    },
    /// An edge of the chart, for a task outside what the chart shows.
    Edge {
        edge: DepEdge,
        label: Option<String>,
    },
}

impl LinkEnd {
    fn slot(&self) -> Option<usize> {
        match self {
            LinkEnd::Bar { slot, .. } | LinkEnd::Point { slot, .. } => Some(*slot),
            LinkEnd::Edge { .. } => None,
        }
    }
}

fn link_end(
    ctx: &LinkContext,
    task_id: &str,
    at: Option<&DepEnd>,
    task_map: &HashMap<&str, &GanttTask>,
    row_map: &HashMap<&str, usize>,
) -> Option<LinkEnd> {
    match at {
        Some(DepEnd::Row { row, day, label }) => {
            let slot = ctx.plan.slots.iter().position(|s| s.row == Some(*row))?;
            let days = (*day - ctx.epoch).num_days();
            // A view that does not show the day: the edge stands in at that
            // side, as a stand-in edge does (`DepEnd::Edge`).
            if let Some(view_days) = ctx.view_days {
                let edge = if days < 0 {
                    Some(DepEdge::Start)
                } else if days >= view_days {
                    Some(DepEdge::End)
                } else {
                    None
                };
                if let Some(edge) = edge {
                    return Some(LinkEnd::Edge {
                        edge,
                        label: label.clone(),
                    });
                }
            }
            let x = ctx.axis.x(days as f64);
            Some(LinkEnd::Point {
                slot,
                x,
                label: label.clone(),
            })
        }
        Some(DepEnd::Edge { edge, label }) => Some(LinkEnd::Edge {
            edge: *edge,
            label: label.clone(),
        }),
        None => {
            let task = task_map.get(task_id)?;
            let slot = *row_map.get(task_id)?;
            let placement = Placement::of(task, None, ctx.epoch, ctx.view_days);
            let Placement::Shown(shown) = placement else {
                return None;
            };
            let left = ctx.axis.x(shown.start);
            let right = if is_zero_duration(task) {
                left
            } else {
                ctx.axis.x(shown.end)
            };
            let top = ctx.plan.bar_top(&ctx.plan.slots[slot]);
            let barless = is_zero_duration(task)
                || task_row_of(ctx.rows, &ctx.plan.slots[slot])
                    .is_some_and(|row| row.shape == BarShape::Point);
            Some(LinkEnd::Bar {
                slot,
                left,
                right,
                top,
                barless,
            })
        }
    }
}

/// A styled edge (docs/design/dependency-states.md): from just inside the end
/// of the blocker's bar straight down (or up) to the middle of the blocked row,
/// and right into the blocked bar. A blocked bar that starts before the edge
/// leaves turns back along the blocked row's near border and comes in from the
/// left. A stand-in row point stands for a bar; a stand-in edge draws the edge
/// along the drawn end's row to that edge, with the label there.
fn styled_link(
    ctx: &LinkContext,
    dep: &GanttDep,
    emphasis: Emphasis,
    task_map: &HashMap<&str, &GanttTask>,
    row_map: &HashMap<&str, usize>,
) -> Option<StyledLink> {
    let from = link_end(
        ctx,
        &dep.blocker_task_id,
        dep.blocker_at.as_ref(),
        task_map,
        row_map,
    )?;
    let to = link_end(
        ctx,
        &dep.blocked_task_id,
        dep.blocked_at.as_ref(),
        task_map,
        row_map,
    )?;
    let (from_slot, to_slot) = (from.slot(), to.slot());
    let in_window = match (from_slot, to_slot) {
        (Some(a), Some(b)) => dep_incident_to_window(a, b, ctx.row_window),
        (Some(a), None) | (None, Some(a)) => row_in_window(a, ctx.row_window),
        (None, None) => false,
    };
    if from_slot.is_some() && from_slot == to_slot {
        return None;
    }
    let slot_mid = |slot: usize| {
        let s = &ctx.plan.slots[slot];
        s.y_top + s.height / 2.0
    };
    let left_edge = ctx.axis.label_w;
    let right_edge = ctx.days_right;
    let color = dep_color(dep.state);
    // A blocked task without a bar draws its mark over the edge's head, so
    // the head is cut off the line, whatever shape the route takes: in from
    // the chart's edge as much as from a bar (docs/design/dep-routing.md, 3.4).
    let barless = matches!(to, LinkEnd::Bar { barless: true, .. });
    let mut labels = Vec::new();
    let mut branch = None;
    let (points, tip_right) = match (&from, &to) {
        (LinkEnd::Edge { .. }, LinkEnd::Edge { .. }) => return None,
        // The blocked task lies outside: along the blocker's row to the edge.
        (_, LinkEnd::Edge { edge, label }) => {
            let slot = from_slot?;
            let y = slot_mid(slot);
            let (x0, x1) = match (&from, edge) {
                (LinkEnd::Bar { right, .. }, DepEdge::End) => (*right, right_edge),
                (LinkEnd::Bar { left, .. }, DepEdge::Start) => (*left, left_edge),
                (LinkEnd::Point { x, .. }, DepEdge::End) => (*x, right_edge),
                (LinkEnd::Point { x, .. }, DepEdge::Start) => (*x, left_edge),
                (LinkEnd::Edge { .. }, _) => return None,
            };
            if let Some(text) = label {
                let (lx, anchor) = match edge {
                    DepEdge::End => (x1 - ARROW_HEAD - DEP_LABEL_GAP_PX, TextAnchor::End),
                    DepEdge::Start => (x1 + ARROW_HEAD + DEP_LABEL_GAP_PX, TextAnchor::Start),
                };
                labels.extend(link_label(lx, y - GRID_LABEL_FONT_PX, text, anchor, color));
            }
            (vec![(x0, y), (x1, y)], *edge == DepEdge::End)
        }
        // The blocker lies outside: from the edge along the blocked row.
        (LinkEnd::Edge { edge, label }, _) => {
            let slot = to_slot?;
            let y = slot_mid(slot);
            let x0 = match edge {
                DepEdge::Start => left_edge,
                DepEdge::End => right_edge,
            };
            let x1 = match &to {
                LinkEnd::Bar { left, .. } => *left - DEP_TIP_GAP_PX,
                LinkEnd::Point { x, .. } => *x,
                LinkEnd::Edge { .. } => return None,
            };
            if let Some(text) = label {
                let (lx, anchor) = match edge {
                    DepEdge::Start => (x0 + DEP_LABEL_GAP_PX, TextAnchor::Start),
                    DepEdge::End => (x0 - DEP_LABEL_GAP_PX, TextAnchor::End),
                };
                labels.extend(link_label(lx, y - GRID_LABEL_FONT_PX, text, anchor, color));
            }
            // The head points away from the edge the route comes in from,
            // wherever the tip falls: a tip at a milestone on the chart's
            // first day lies left of the left edge, and still points right.
            (vec![(x0, y), (x1, y)], *edge == DepEdge::Start)
        }
        _ => {
            let (from_slot, to_slot) = (from_slot?, to_slot?);
            let down = to_slot > from_slot;
            let (sx, sy) = match &from {
                LinkEnd::Bar {
                    left, right, top, ..
                } => {
                    let x = (*right - DEP_EXIT_INSET_PX)
                        .max(*left + (*right - *left).min(DEP_EXIT_INSET_PX) / 2.0);
                    (x, if down { *top + ctx.bar_h } else { *top })
                }
                LinkEnd::Point { x, .. } => (*x, slot_mid(from_slot)),
                LinkEnd::Edge { .. } => return None,
            };
            let ey = slot_mid(to_slot);
            let ex = match &to {
                LinkEnd::Bar { left, .. } => *left - DEP_TIP_GAP_PX,
                LinkEnd::Point { x, .. } => *x,
                LinkEnd::Edge { .. } => return None,
            };
            if let LinkEnd::Point {
                label: Some(text), ..
            } = &to
            {
                labels.extend(link_label(
                    ex + ARROW_HEAD + DEP_LABEL_GAP_PX,
                    ey,
                    text,
                    TextAnchor::Start,
                    color,
                ));
            }
            if let LinkEnd::Point {
                label: Some(text),
                x,
                ..
            } = &from
            {
                labels.extend(link_label(
                    *x + DEP_LABEL_GAP_PX,
                    sy - GRID_LABEL_FONT_PX,
                    text,
                    TextAnchor::Start,
                    color,
                ));
            }
            let trunk_from_and_range = |from: &LinkEnd| match from {
                LinkEnd::Bar { left, right, .. } => Some((
                    TrunkFrom::Bar(from_slot),
                    (*left + DEP_EXIT_INSET_PX.min((*right - *left) / 2.0)).min(sx),
                    sx,
                )),
                // A point's trunk moves right inside its day.
                LinkEnd::Point { x, .. } => Some((
                    TrunkFrom::Point(from_slot, x.to_bits()),
                    sx,
                    (*x + ctx.axis.px_per_day).max(sx),
                )),
                LinkEnd::Edge { .. } => None,
            };
            let (trunk_from, min_x, max_x) = trunk_from_and_range(&from)?;
            let points = if ex - DEP_EXIT_INSET_PX >= sx {
                // A branch straight in keeps its trunk short of the blocked
                // bar's head; a branch round the border turns back anyway.
                let max_x = max_x.min(ex - DEP_EXIT_INSET_PX).max(sx);
                branch = Some(LinkBranch {
                    from: trunk_from,
                    x: sx,
                    y: sy,
                    ey,
                    ex,
                    turn: None,
                    min_x,
                    max_x,
                    barless,
                });
                vec![(sx, sy), (sx, ey), (ex, ey)]
            } else {
                let s = &ctx.plan.slots[to_slot];
                let border = if down { s.y_top } else { s.y_bottom() };
                let back = (ex - DEP_DETOUR_PX).max(DEP_CORNER_PX);
                // The trunk may move left inside the bar, but no nearer the
                // turn back than two corners, so the leg along the border
                // keeps its rounded turns.
                let min_x = min_x.max(back + 2.0 * DEP_CORNER_PX).min(sx);
                branch = Some(LinkBranch {
                    from: trunk_from,
                    x: sx,
                    y: sy,
                    ey,
                    ex,
                    turn: Some((border, back)),
                    min_x,
                    max_x,
                    barless,
                });
                vec![(sx, sy), (sx, border), (back, border), (back, ey), (ex, ey)]
            };
            (points, true)
        }
    };
    let (tx, ty) = *points.last()?;
    let head = if tip_right { -ARROW_HEAD } else { ARROW_HEAD };
    let right = points
        .iter()
        .map(|&(x, _)| x)
        .chain([tx + head])
        .chain(labels.iter().filter_map(|p| match p {
            Primitive::Rect(r) => Some(r.x + r.width),
            _ => None,
        }))
        .fold(f64::NEG_INFINITY, f64::max);
    let prim = PathPrim {
        d: String::new(),
        stroke: color,
        stroke_width: emphasis.width(),
        semantic: emphasis.semantic(dep.state == Some(DepState::Delayed)),
    };
    // An edge outside the row window is not drawn (`bundle_links`), so it is
    // left whole.
    let (path, head) = if barless && in_window {
        let (line, head) = split_route(&points, tip_right);
        (
            cut_path(PathPrim {
                d: line,
                ..prim.clone()
            }),
            Some(cut_path(PathPrim { d: head, ..prim })),
        )
    } else {
        let d = format!(
            "{} M {} {} L {tx} {ty} L {} {}",
            rounded_path(&points),
            tx + head,
            ty - ARROW_HEAD,
            tx + head,
            ty + ARROW_HEAD,
        );
        (Primitive::Path(PathPrim { d, ..prim }), None)
    };
    Some(StyledLink {
        path,
        head,
        labels,
        right,
        branch,
        visible: in_window,
    })
}

/// The path of a route of points, with its arrow head at the last point.
fn link_d(points: &[(f64, f64)], tip_right: bool) -> String {
    let Some(&(tx, ty)) = points.last() else {
        return String::new();
    };
    let head = if tip_right { -ARROW_HEAD } else { ARROW_HEAD };
    format!(
        "{} M {} {} L {tx} {ty} L {} {}",
        rounded_path(points),
        tx + head,
        ty - ARROW_HEAD,
        tx + head,
        ty + ARROW_HEAD,
    )
}

/// How an edge is drawn against the highlighted task
/// (docs/design/dep-routing.md, 3.4) and, with none, under the tiered
/// weighting (3.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Emphasis {
    /// No task is highlighted, and the edges are weighted alike.
    Plain,
    /// The edge blocks or is blocked by the highlighted task.
    Strong,
    /// Another task is highlighted.
    Dim,
    /// Tiered, no task highlighted: an edge that holds a task up (`delayed`).
    Alert,
    /// Tiered, no task highlighted: an open edge that holds nothing up.
    Muted,
}

impl Emphasis {
    fn of(dep: &GanttDep, style: EdgeStyle) -> Self {
        match style.highlight {
            Some(id) if dep.blocker_task_id == id || dep.blocked_task_id == id => Emphasis::Strong,
            Some(_) => Emphasis::Dim,
            None => match (style.emphasis, dep.state) {
                (DepEmphasis::Flat, _) => Emphasis::Plain,
                (DepEmphasis::Tiered, Some(DepState::Delayed)) => Emphasis::Alert,
                // A done edge keeps its colour and weight.
                (DepEmphasis::Tiered, Some(DepState::Done)) => Emphasis::Plain,
                (DepEmphasis::Tiered, _) => Emphasis::Muted,
            },
        }
    }

    fn width(self) -> f64 {
        match self {
            Emphasis::Strong => DEP_HIGHLIGHT_WIDTH_PX,
            Emphasis::Alert => DEP_ALERT_WIDTH_PX,
            Emphasis::Muted => DEP_MUTED_WIDTH_PX,
            Emphasis::Plain | Emphasis::Dim => 1.5,
        }
    }

    /// The semantic of an edge path; a dimmed path is drawn at
    /// `DEP_DIM_OPACITY`, a muted one at `DEP_MUTED_OPACITY`.
    fn semantic(self, delayed: bool) -> PathSemantic {
        match (self, delayed) {
            (Emphasis::Dim, false) => PathSemantic::DimmedDependencyArrow,
            (Emphasis::Dim, true) => PathSemantic::DimmedDelayedDependencyArrow,
            (Emphasis::Muted, false) => PathSemantic::MutedDependencyArrow,
            (_, false) => PathSemantic::DependencyArrow,
            (_, true) => PathSemantic::DelayedDependencyArrow,
        }
    }
}

/// The styled edges as drawn: the edges leaving one blocker the same way, in
/// the same colour and the same emphasis, share one trunk and branch off at
/// their rows; a trunk that runs over another blocker's moves aside
/// (docs/design/dep-routing.md, 3.1 and 3.2). Dimmed paths come first, under
/// the rest.
///
/// The trunks are placed from every edge, in the row window or not, so a
/// trunk keeps its x as the chart scrolls; then only the edges in the window
/// are drawn, a bundle with its trunk and the branches in the window.
///
/// An edge into a task without a bar is split (docs/design/dep-routing.md,
/// 3.4), drawn on its own or in a bundle: its line stays with the rest, under
/// the bars, and its head (the last short run and the arrow) comes back
/// second, to be drawn over the bars.
fn bundle_links(links: Vec<StyledLink>) -> (Vec<Primitive>, Vec<Primitive>) {
    struct Bundle {
        key: (TrunkFrom, bool, ColorId, PathSemantic, u64),
        stroke: ColorId,
        width: f64,
        semantic: PathSemantic,
        /// Each edge's branch, its path and head as drawn on its own, and
        /// whether it is in the row window.
        branches: Vec<(LinkBranch, Primitive, Option<Primitive>, bool)>,
        x: f64,
        /// Where the bundle's first edge came in the chart's order.
        at: usize,
    }
    let mut singles: Vec<(usize, Primitive)> = Vec::new();
    let mut heads: Vec<(usize, Primitive)> = Vec::new();
    // The bundles in the order their first edges came in, and where each key's
    // bundle is in that list. The map only finds a bundle; the order is the
    // list's, so the output does not follow the map's order.
    let mut bundles: Vec<Bundle> = Vec::new();
    let mut bundle_of: HashMap<(TrunkFrom, bool, ColorId, PathSemantic, u64), usize> =
        HashMap::new();
    for (at, link) in links.into_iter().enumerate() {
        let visible = link.visible;
        let (Some(path), Some(b)) = (link.path.as_path(), link.branch) else {
            // Drawn on its own, split at its head as `styled_link` cut it
            if visible {
                singles.push((at, link.path));
                heads.extend(link.head.map(|head| (at, head)));
            }
            continue;
        };
        let key = (
            b.from,
            b.ey > b.y,
            path.stroke,
            path.semantic,
            path.stroke_width.to_bits(),
        );
        match bundle_of.get(&key) {
            Some(&i) => bundles[i].branches.push((b, link.path, link.head, visible)),
            None => {
                bundle_of.insert(key, bundles.len());
                bundles.push(Bundle {
                    key,
                    stroke: path.stroke,
                    width: path.stroke_width,
                    semantic: path.semantic,
                    x: b.x,
                    at,
                    branches: vec![(b, link.path, link.head, visible)],
                });
            }
        }
    }

    // Move each trunk off the ones placed before it: top blocker first, and
    // on one row the trunk furthest right first.
    let span = |bundle: &Bundle| {
        let y = bundle.branches[0].0.y;
        bundle.branches.iter().fold((y, y), |(lo, hi), (b, ..)| {
            let far = b.trunk_end();
            (lo.min(far), hi.max(far))
        })
    };
    let slot_of = |from: TrunkFrom| match from {
        TrunkFrom::Bar(s) | TrunkFrom::Point(s, _) => s,
    };
    let mut order: Vec<usize> = (0..bundles.len()).collect();
    order.sort_by(|&a, &b| {
        let (fa, fb) = (bundles[a].key.0, bundles[b].key.0);
        slot_of(fa)
            .cmp(&slot_of(fb))
            .then(bundles[b].x.total_cmp(&bundles[a].x))
    });
    // The trunks placed so far, by the column of `DEP_TRUNK_GAP_PX` their x
    // falls in. A trunk closer than the gap to `x` falls in `x`'s column or
    // the one either side, so these three are all a clash has to look at; the
    // answer is the same as looking at every trunk placed.
    let column = |x: f64| (x / DEP_TRUNK_GAP_PX).floor() as i64;
    // In each column, the x of each trunk placed and the rows it runs over.
    type Column = Vec<(f64, (f64, f64))>;
    let mut placed: HashMap<i64, Column> = HashMap::new();
    for &i in &order {
        let (lo, hi) = span(&bundles[i]);
        let first = bundles[i].branches[0].0;
        let (min_x, max_x) = bundles[i]
            .branches
            .iter()
            .fold((first.min_x, first.max_x), |(a, b), (br, ..)| {
                (a.max(br.min_x), b.min(br.max_x))
            });
        let step = match first.from {
            TrunkFrom::Bar(_) => -DEP_TRUNK_GAP_PX,
            TrunkFrom::Point(..) => DEP_TRUNK_GAP_PX,
        };
        let clash = |x: f64| {
            let c = column(x);
            (c - 1..=c + 1).any(|c| {
                placed.get(&c).is_some_and(|trunks| {
                    trunks.iter().any(|&(px, (plo, phi))| {
                        (x - px).abs() < DEP_TRUNK_GAP_PX && lo <= phi && plo <= hi
                    })
                })
            })
        };
        let mut x = first.x;
        while clash(x) {
            let next = x + step;
            if next < min_x - 1e-9 || next > max_x + 1e-9 {
                x = first.x;
                break;
            }
            x = next;
        }
        bundles[i].x = x;
        placed.entry(column(x)).or_default().push((x, (lo, hi)));
    }

    let mut out = singles;
    for bundle in bundles {
        let moved = bundle.x != bundle.branches[0].0.x;
        let at = bundle.at;
        let styled_path = |d: String, flat: bool| {
            let path = PathPrim {
                d,
                stroke: bundle.stroke,
                stroke_width: bundle.width,
                semantic: bundle.semantic,
            };
            if flat {
                cut_path(path)
            } else {
                Primitive::Path(path)
            }
        };
        // Whether the bundle has a branch into a task without a bar, read off
        // every branch, in the row window or not: a path is drawn with the
        // same ends wherever the chart is scrolled.
        let cut = bundle.branches.iter().any(|(b, ..)| b.barless);
        if bundle.branches.len() == 1 && !moved {
            // The route drawn on its own, as `styled_link` drew (and split) it
            let (_, path, head, visible) = &bundle.branches[0];
            if *visible {
                out.push((at, path.clone()));
                heads.extend(head.clone().map(|head| (at, head)));
            }
            continue;
        }
        let shown: Vec<LinkBranch> = bundle
            .branches
            .iter()
            .filter(|(.., visible)| *visible)
            .map(|(b, ..)| *b)
            .collect();
        if shown.is_empty() {
            continue;
        }
        let x = bundle.x;
        let (d, branch_heads) = if shown.len() == 1 {
            let b = shown[0];
            let points = branch_points(x, &b);
            if b.barless {
                let (line, head) = split_route(&points, true);
                (line, vec![head])
            } else {
                (link_d(&points, true), Vec::new())
            }
        } else {
            trunk_d(x, &shown)
        };
        out.push((at, styled_path(d, cut)));
        if !branch_heads.is_empty() {
            heads.push((at, styled_path(branch_heads.join(" "), true)));
        }
    }
    // Faint paths under the rest; otherwise the order the edges came in.
    let order = |list: &mut Vec<(usize, Primitive)>| {
        list.sort_by_key(|(at, p)| {
            let faint = p
                .as_path()
                .is_some_and(|path| path.semantic.is_faint_edge());
            (!faint, *at)
        });
    };
    order(&mut out);
    order(&mut heads);
    (
        out.into_iter().map(|(_, p)| p).collect(),
        heads.into_iter().map(|(_, p)| p).collect(),
    )
}

impl LinkBranch {
    /// Where the trunk turns off into this branch: the blocked row's middle,
    /// or for a route round the row's border, that border.
    fn trunk_end(&self) -> f64 {
        match self.turn {
            None => self.ey,
            Some((border, _)) => border,
        }
    }
}

/// One trunk at `x` and its branches: down (or up) from the blocker to the
/// furthest row, a rounded turn into each row, and an arrow head at each
/// blocked bar. A branch round its row's border turns off the trunk at the
/// border, runs back left along it, and turns into the bar's head.
fn trunk_d(x: f64, branches: &[LinkBranch]) -> (String, Vec<String>) {
    let y = branches[0].y;
    let corner = |b: &LinkBranch| {
        DEP_CORNER_PX
            .min((b.ey - y).abs() / 2.0)
            .min((b.ex - x).abs() / 2.0)
    };
    let far = branches
        .iter()
        .max_by(|a, b| {
            (a.trunk_end() - y)
                .abs()
                .total_cmp(&(b.trunk_end() - y).abs())
        })
        .expect("a bundle has a branch");
    let dir = sign(far.trunk_end() - y);
    // Where a branch leaves the trunk: a branch round the border redraws the
    // trunk's last leg (up to two corners) so its own turns are rounded the
    // same as a route drawn on its own.
    let leave = |b: &LinkBranch| match b.turn {
        None => b.ey - dir * corner(b),
        Some((border, _)) => border - dir * (2.0 * DEP_CORNER_PX).min((border - y).abs()),
    };
    let mut d = format!("M {x} {y} L {x} {}", leave(far));
    // The heads of the branches into tasks without a bar, drawn over the bars
    let mut heads = Vec::new();
    for b in branches {
        let (ey, ex) = (b.ey, b.ex);
        match b.turn {
            None => {
                let r = corner(b);
                if b.barless {
                    // The branch's last run starts after its turn, at `x + r`.
                    let cut_x = head_cut(x + r, ex, true);
                    d.push_str(&format!(
                        " M {x} {} Q {x} {ey} {} {ey} L {cut_x} {ey}",
                        ey - dir * r,
                        x + r,
                    ));
                    heads.push(head_d(cut_x, ex, ey, true));
                    continue;
                }
                d.push_str(&format!(
                    " M {x} {} Q {x} {ey} {} {ey} L {ex} {ey}",
                    ey - dir * r,
                    x + r,
                ));
            }
            Some((border, back)) => {
                let points = [
                    (x, leave(b)),
                    (x, border),
                    (back, border),
                    (back, ey),
                    (ex, ey),
                ];
                if b.barless {
                    let (line, head) = split_route(&points, true);
                    d.push(' ');
                    d.push_str(&line);
                    heads.push(head);
                    continue;
                }
                let route = rounded_path(&points);
                d.push(' ');
                d.push_str(&route);
            }
        }
        d.push_str(&format!(
            " M {} {} L {ex} {ey} L {} {}",
            ex - ARROW_HEAD,
            ey - ARROW_HEAD,
            ex - ARROW_HEAD,
            ey + ARROW_HEAD,
        ));
    }
    (d, heads)
}

/// A route into a task without a bar, split in two (docs/design/dep-routing.md,
/// 3.4): the line up to `cut_x`, and the head (the last short run from
/// `cut_x` to the tip, and the arrow). The head points right (`tip_right`), or
/// left for an edge in from the chart's right edge. The line keeps every
/// corner as `rounded_path` draws the whole route, and the two meet end to end
/// at `(cut_x, ty)`; drawn with flat ends (`cut_path`), no point of the seam
/// is painted twice.
fn split_route(points: &[(f64, f64)], tip_right: bool) -> (String, String) {
    let n = points.len();
    let (tx, ty) = points[n - 1];
    // The last run starts where the last corner ends; a route of one run, at
    // its start.
    let run_x = if n >= 3 {
        let (px, py) = points[n - 2];
        let (qx, qy) = points[n - 3];
        let len_in = (px - qx).abs() + (py - qy).abs();
        let len_out = (tx - px).abs() + (ty - py).abs();
        px + sign(tx - px) * DEP_CORNER_PX.min(len_in / 2.0).min(len_out / 2.0)
    } else {
        points[0].0
    };
    let cut_x = head_cut(run_x, tx, tip_right);
    let whole = rounded_path(points);
    let tail = format!(" L {tx} {ty}");
    let line = format!(
        "{} L {cut_x} {ty}",
        whole.strip_suffix(&tail).unwrap_or(&whole)
    );
    (line, head_d(cut_x, tx, ty, tip_right))
}

/// The two parts of an edge cut at its head (docs/design/dep-routing.md, 3.4).
/// A solid edge's are drawn with flat ends, so the seam is painted once. A
/// dashed edge keeps the round ends every dashed edge has: the ends shape each
/// dash, so flat ends would draw the dashes of the same edge longer apart.
fn cut_path(path: PathPrim) -> Primitive {
    if path.semantic.is_dashed() {
        Primitive::Path(path)
    } else {
        Primitive::FlatPath(path)
    }
}

/// Where the line of a route into a task without a bar stops and its head
/// starts: an arrow head back from the tip `tx`, or the start of the last run
/// `run_x` if that is nearer, and never past the tip. The head points right
/// (`tip_right`) or left.
fn head_cut(run_x: f64, tx: f64, tip_right: bool) -> f64 {
    if tip_right {
        (tx - ARROW_HEAD).max(run_x).min(tx)
    } else {
        (tx + ARROW_HEAD).min(run_x).max(tx)
    }
}

/// The head of a route into a task without a bar: the last run from `cut_x`
/// to the tip `(tx, ty)`, and the arrow, pointing right (`tip_right`) or left.
fn head_d(cut_x: f64, tx: f64, ty: f64, tip_right: bool) -> String {
    let back = if tip_right {
        tx - ARROW_HEAD
    } else {
        tx + ARROW_HEAD
    };
    format!(
        "M {cut_x} {ty} L {tx} {ty} M {back} {} L {tx} {ty} L {back} {}",
        ty - ARROW_HEAD,
        ty + ARROW_HEAD,
    )
}

/// The points of a branch's route from a trunk at `x`.
fn branch_points(x: f64, b: &LinkBranch) -> Vec<(f64, f64)> {
    match b.turn {
        None => vec![(x, b.y), (x, b.ey), (b.ex, b.ey)],
        Some((border, back)) => vec![
            (x, b.y),
            (x, border),
            (back, border),
            (back, b.ey),
            (b.ex, b.ey),
        ],
    }
}

/// An orthogonal polyline as a path with its corners rounded by
/// `DEP_CORNER_PX` (less where a leg is too short for it).
fn rounded_path(points: &[(f64, f64)]) -> String {
    let mut d = String::new();
    let Some(&(x0, y0)) = points.first() else {
        return d;
    };
    d.push_str(&format!("M {x0} {y0}"));
    for i in 1..points.len() {
        let (x, y) = points[i];
        let Some(&(nx, ny)) = points.get(i + 1) else {
            d.push_str(&format!(" L {x} {y}"));
            break;
        };
        let (px, py) = points[i - 1];
        let len_in = (x - px).abs() + (y - py).abs();
        let len_out = (nx - x).abs() + (ny - y).abs();
        let r = DEP_CORNER_PX.min(len_in / 2.0).min(len_out / 2.0);
        let (ix, iy) = (x - sign(x - px) * r, y - sign(y - py) * r);
        let (ox, oy) = (x + sign(nx - x) * r, y + sign(ny - y) * r);
        d.push_str(&format!(" L {ix} {iy} Q {x} {y} {ox} {oy}"));
    }
    d
}

/// -1, 0 or 1 by the sign of `v`. `f64::signum` gives 1 for 0, which would
/// bend a straight leg sideways.
fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// A label at a styled edge's stand-in end, on a band of the chart's ground.
fn link_label(x: f64, cy: f64, text: &str, anchor: TextAnchor, color: ColorId) -> [Primitive; 2] {
    let w = text_width_weighted_px(text, GRID_LABEL_FONT_PX, None);
    let left = match anchor {
        TextAnchor::End => x - w,
        TextAnchor::Middle => x - w / 2.0,
        TextAnchor::Start => x,
    };
    let [band, mut label] = colored_note_with_band(left, cy, text, None, color);
    if let Primitive::Text(t) = &mut label {
        t.x = x;
        t.anchor = Some(anchor);
    }
    [band, label]
}

/// The days the grid draws a line on. A view draws none on the day past its
/// last, whose label would name a day it does not show.
fn grid_days_in(
    scale: Scale,
    epoch: NaiveDate,
    total_days: i64,
    drawn_days: i64,
    options: &ChartOptions,
) -> Vec<NaiveDate> {
    let days = grid_days_of(scale, epoch, total_days, drawn_days);
    match options.view {
        Some(_) => days
            .into_iter()
            .filter(|d| (*d - epoch).num_days() < total_days)
            .collect(),
        None => days,
    }
}

/// The progress line drawn `by_row` over every row of the plan. A task is done
/// only when its row's state is `done`: one at 100% that is not done bends to its
/// end, so a task left open shows.
fn by_row_progress_line(
    graph: &GanttGraph,
    rows: Option<&[GanttRow]>,
    plan: &RowPlan,
    axis: &XAxis,
    epoch: NaiveDate,
    today_x: f64,
) -> Vec<(f64, f64)> {
    let line_rows: Vec<(f64, f64, Option<f64>)> = plan
        .slots
        .iter()
        .map(|slot| {
            let bend = slot.task.and_then(|i| {
                let t = &graph.tasks[i];
                let state = task_row_of(rows, slot).and_then(|m| m.state);
                let done = state == Some(BarState::Done);
                by_row_bend(
                    axis.x(t.start_days(epoch)),
                    axis.x(t.end_days(epoch)),
                    t.progress(),
                    done,
                    today_x,
                )
            });
            (slot.y_top, slot.y_bottom(), bend)
        })
        .collect();
    progress_line_by_row(&line_rows, today_x)
}

/// The chart's first day: the view's, or, without a view, the earlier of the
/// first task's start (`epoch`) and the first day a styled edge's row point
/// stands on, so the point is on the chart as a task's bar is.
fn chart_epoch(epoch: NaiveDate, deps: &[GanttDep], options: &ChartOptions) -> NaiveDate {
    options.view.map_or_else(
        || dep_row_days(deps).fold(epoch, NaiveDate::min),
        |v| v.from,
    )
}

/// The days the row points of styled edges stand on (`DepEnd::Row`).
fn dep_row_days(deps: &[GanttDep]) -> impl Iterator<Item = NaiveDate> + '_ {
    deps.iter()
        .flat_map(|d| [d.blocker_at.as_ref(), d.blocked_at.as_ref()])
        .flatten()
        .filter_map(|at| match at {
            DepEnd::Row { day, .. } => Some(*day),
            DepEnd::Edge { .. } => None,
        })
}

/// The days the chart spans: the view's, or every task's, deadline's and
/// styled edge row point's.
fn chart_days(
    tasks: &[GanttTask],
    deps: &[GanttDep],
    rows: Option<&[GanttRow]>,
    epoch: NaiveDate,
    options: &ChartOptions,
) -> i64 {
    match options.view {
        Some(view) => view.days(),
        None => span_days(tasks, deps, rows, epoch),
    }
}

/// The days the chart draws a column for (`drawn_days_of`). A view's days are
/// its own: a milestone past them is not drawn, and one inside is in them.
fn chart_drawn_days(
    tasks: &[GanttTask],
    epoch: NaiveDate,
    total_days: i64,
    options: &ChartOptions,
) -> i64 {
    match options.view {
        Some(_) => total_days,
        None => drawn_days_of(tasks, epoch, total_days),
    }
}

/// The tasks a view shows whole, whose percent labels are drawn; every task
/// without a view.
fn whole_in_view(tasks: &[GanttTask], epoch: NaiveDate, view_days: Option<i64>) -> Vec<GanttTask> {
    tasks
        .iter()
        .filter(|t| match Placement::of(t, None, epoch, view_days) {
            Placement::Shown(s) => !s.cut_left && !s.cut_right,
            _ => false,
        })
        .cloned()
        .collect()
}

/// Where a task sits against the days a view shows.
#[derive(Debug, Clone, Copy)]
enum Placement {
    /// Drawn, perhaps cut at the view's ends.
    Shown(ShownSpan),
    /// Wholly before the view; the day is its last.
    Before(NaiveDate),
    /// Wholly after the view; the day is its first.
    After(NaiveDate),
}

/// The part of a task a chart draws, in days from the epoch.
#[derive(Debug, Clone, Copy)]
struct ShownSpan {
    start: f64,
    end: f64,
    /// The bar runs on before the view's first day.
    cut_left: bool,
    /// The bar runs on past the view's last day.
    cut_right: bool,
}

impl Placement {
    /// Without a view every task is shown whole, at the days it always had.
    fn of(
        task: &GanttTask,
        row: Option<&TaskRow>,
        epoch: NaiveDate,
        view_days: Option<i64>,
    ) -> Self {
        let start = task.start_days(epoch);
        let end = task.end_days(epoch);
        let whole = ShownSpan {
            start,
            end,
            cut_left: false,
            cut_right: false,
        };
        let Some(days) = view_days else {
            return Placement::Shown(whole);
        };
        let days = days as f64;
        let is_point = row.is_some_and(|r| r.shape == BarShape::Point);
        if is_point || is_zero_duration(task) {
            // A dot or a milestone is a single day: in the view or not.
            let day = if is_point && end > start {
                end - 1.0
            } else {
                start
            };
            let date = epoch + Duration::days(day as i64);
            return if day < 0.0 {
                Placement::Before(date)
            } else if day >= days {
                Placement::After(date)
            } else {
                Placement::Shown(whole)
            };
        }
        if end <= 0.0 {
            Placement::Before(last_day(task, epoch))
        } else if start >= days {
            Placement::After(task.start)
        } else {
            Placement::Shown(ShownSpan {
                start: start.max(0.0),
                end: end.min(days),
                cut_left: start < 0.0,
                cut_right: end > days,
            })
        }
    }
}

/// The last day a task's bar covers.
fn last_day(task: &GanttTask, epoch: NaiveDate) -> NaiveDate {
    let end = task.end_days(epoch);
    let start = task.start_days(epoch);
    let last = if end > start { end - 1.0 } else { start };
    epoch + Duration::days(last as i64)
}

/// The mark at the edge of the view a task runs past: `← M/D` inside the
/// first day, `→ M/D` inside the last.
fn overflow_mark(
    placement: &Placement,
    day: NaiveDate,
    axis: &XAxis,
    total_days: i64,
    cy: f64,
) -> TextPrim {
    let label = format!("{}/{}", day.month(), day.day());
    let (x, anchor, content) = match placement {
        Placement::Before(_) => (
            axis.x(0.0) + OVERFLOW_INSET_PX,
            TextAnchor::Start,
            format!("← {label}"),
        ),
        _ => (
            axis.x(total_days as f64) - OVERFLOW_INSET_PX,
            TextAnchor::End,
            format!("→ {label}"),
        ),
    };
    TextPrim {
        x,
        y: cy,
        content,
        fill: Some(ColorId::Note),
        font_size: Some(GRID_LABEL_FONT_PX),
        font_weight: None,
        anchor: Some(anchor),
        baseline: TextBaseline::Middle,
        semantic: TextSemantic::Overflow,
    }
}

/// The mark at an edge the view cuts a bar, on a band of the chart's ground
/// as a note is, so the bar and its progress do not run under the text. The
/// band takes the mark's width from the same estimate a note's band does.
fn overflow_mark_with_band(mark: TextPrim) -> [Primitive; 2] {
    let width = text_width_weighted_px(&mark.content, GRID_LABEL_FONT_PX, None);
    let height = GRID_LABEL_FONT_PX + 2.0 * NOTE_BAND_PAD_PX;
    let left = match mark.anchor {
        Some(TextAnchor::End) => mark.x - width,
        _ => mark.x,
    };
    [
        Primitive::Rect(RectPrim {
            x: left - NOTE_BAND_PAD_PX,
            y: mark.y - height / 2.0,
            width: width + 2.0 * NOTE_BAND_PAD_PX,
            height,
            fill: ColorId::NoteBg,
            rx: Some(NOTE_BAND_PAD_PX),
            semantic: RectSemantic::OverflowBackground,
        }),
        Primitive::Text(mark),
    ]
}

/// The mark of a task wholly outside the view, in the warn colour when its
/// row is in the warn state.
fn outside_mark(
    placement: &Placement,
    day: NaiveDate,
    axis: &XAxis,
    total_days: i64,
    cy: f64,
    row: Option<&TaskRow>,
) -> TextPrim {
    let mut mark = overflow_mark(placement, day, axis, total_days, cy);
    if row.and_then(|r| r.state) == Some(BarState::Warn) {
        mark.fill = Some(ColorId::WarnStroke);
    }
    mark
}

/// Where the note of a task before the view starts. The mark stands for the
/// bar the view does not show, so the note sits right of the mark, as a note
/// sits right of its bar, and moves right of the diamond only when it would run
/// over it.
fn outside_note_x(mark: &TextPrim, g: &MarkGeometry, note: &str) -> f64 {
    let mark_right = text_right_edge(mark.x, mark.anchor, &mark.content, GRID_LABEL_FONT_PX, None);
    note_x_beside(mark_right, Some(note), g.diamond_cx, None)
}

/// The diamond of a hard deadline centred on `dx`.
fn hard_deadline_prim(dx: f64, cy: f64, tier: ProgressTier) -> Primitive {
    let half = HARD_DEADLINE_HALF_PX;
    Primitive::Polygon(PolygonPrim {
        points: vec![
            (dx, cy - half),
            (dx + half, cy),
            (dx, cy + half),
            (dx - half, cy),
        ],
        fill: ColorId::HardDeadline,
        stroke: ColorId::HardDeadline,
        stroke_width: 1.0,
        tier,
        semantic: PolygonSemantic::HardDeadline,
    })
}

/// The hit area of a task drawn as its mark alone.
fn overflow_bbox(mark: &TextPrim, y: f64, bar_h: f64) -> BBox {
    let w = text_width_weighted_px(&mark.content, GRID_LABEL_FONT_PX, None);
    let x = match mark.anchor {
        Some(TextAnchor::End) => mark.x - w,
        _ => mark.x,
    };
    BBox {
        x,
        y,
        width: w,
        height: bar_h,
    }
}

/// The tooltip of a task's group.
fn task_tooltip(task: &GanttTask) -> String {
    let prog_pct = task.progress_pct.clamp(0, 100);
    let end_label = task.end.map(format_date).unwrap_or_else(|| {
        format_date(
            task.start
                .checked_add_signed(Duration::days(1))
                .unwrap_or(task.start),
        )
    });
    format!(
        "{}: {} – {} ({prog_pct}%)",
        task.title,
        format_date(task.start),
        end_label,
    )
}

/// The days the chart spans: through the last task's end, through the last
/// hard deadline a task row gives, so its diamond is on the chart, and through
/// the last day a styled edge's row point stands on. A chart without marks or
/// row points spans what it spanned before them.
fn span_days(
    tasks: &[GanttTask],
    deps: &[GanttDep],
    rows: Option<&[GanttRow]>,
    epoch: NaiveDate,
) -> i64 {
    let points = dep_row_days(deps).map(|d| (d - epoch).num_days() + 1);
    let deadlines = rows
        .into_iter()
        .flatten()
        .filter_map(|r| match r {
            GanttRow::Task(t) => t.hard_deadline,
            GanttRow::Group { .. } => None,
        })
        .map(|d| (d - epoch).num_days() + 1);
    deadlines
        .chain(points)
        .fold(total_days_of(tasks, epoch), i64::max)
}

/// The task row drawn on `slot`, when the caller's row list gives one.
fn task_row_of<'a>(rows: Option<&'a [GanttRow]>, slot: &super::rows::Slot) -> Option<&'a TaskRow> {
    match rows?.get(slot.row?)? {
        GanttRow::Task(t) => Some(t),
        GanttRow::Group { .. } => None,
    }
}

/// The radius of a `point` row's dot: a quarter of the bar, so the dot is half
/// the bar across. Drawing the dot and placing its note both read this, so a
/// note starts right of the dot however tall the bar or narrow the day.
fn point_radius(bar_h: f64) -> f64 {
    bar_h / 4.0
}

/// Where a task row's marks sit across the chart. Drawing and the width both
/// read this, so a note cannot run past the chart.
#[derive(Debug, Clone, Copy)]
struct MarkGeometry {
    /// The centre of the dot of a `point` row.
    point_cx: Option<f64>,
    /// The centre of the hard deadline's diamond: the middle of its day.
    diamond_cx: Option<f64>,
    /// Where the note starts: right of the bar (or dot), or right of the
    /// diamond when the note would run over it.
    note_x: f64,
}

impl MarkGeometry {
    fn of(
        task: &GanttTask,
        row: &TaskRow,
        axis: &XAxis,
        epoch: NaiveDate,
        view_days: Option<i64>,
        bar_h: f64,
    ) -> Self {
        let start = task.start_days(epoch);
        let end = task.end_days(epoch);
        // The middle of the span's last day; a span of no days is its start day.
        let last_day_mid = if end > start {
            axis.x(end) - axis.px_per_day / 2.0
        } else {
            axis.x(start) + axis.px_per_day / 2.0
        };
        let point_cx = (row.shape == BarShape::Point).then_some(last_day_mid);
        // A deadline before the chart's first day has no column to sit in.
        let diamond_cx = row
            .hard_deadline
            .filter(|d| *d >= epoch)
            .filter(|d| view_days.is_none_or(|days| (*d - epoch).num_days() < days))
            .map(|d| axis.day_x(epoch, d) + axis.px_per_day / 2.0);
        let bar_right = match point_cx {
            Some(cx) => cx + point_radius(bar_h),
            None => axis.x(end).max(axis.x(start)),
        };
        // A bar a view cuts ends at the view's last day.
        let bar_right = match view_days {
            Some(days) => bar_right.min(axis.x(days as f64)),
            None => bar_right,
        };
        Self {
            point_cx,
            diamond_cx,
            note_x: note_x_beside(bar_right, row.note.as_deref(), diamond_cx, point_cx),
        }
    }
}

/// Where a note starts. A note speaks of its bar, so it sits right of the bar
/// (`bar_right`); only when it would run over the hard deadline's diamond does
/// it move right of the diamond. For a dot, the line from the dot to a later
/// diamond is in the way as the diamond is.
fn note_x_beside(
    bar_right: f64,
    note: Option<&str>,
    diamond_cx: Option<f64>,
    point_cx: Option<f64>,
) -> f64 {
    note_x_from(bar_right + NOTE_GAP_PX, note, diamond_cx, point_cx)
}

/// Where a note that would start at `x` starts: at `x`, or right of the hard
/// deadline's diamond when the note would run over it (`note_x_beside`).
fn note_x_from(x: f64, note: Option<&str>, diamond_cx: Option<f64>, point_cx: Option<f64>) -> f64 {
    let Some(c) = diamond_cx else {
        return x;
    };
    let half = HARD_DEADLINE_HALF_PX;
    let left = match point_cx {
        Some(px) if c > px => px,
        _ => c - half,
    };
    let right = c + half;
    let width = note.map_or(0.0, |n| text_width_weighted_px(n, GRID_LABEL_FONT_PX, None));
    if x < right && x + width > left {
        right + NOTE_GAP_PX
    } else {
        x
    }
}

/// A note at `x` in `color`, and the band under it, as a row's note is drawn.
fn colored_note_with_band(
    x: f64,
    cy: f64,
    note: &str,
    _state: Option<BarState>,
    color: ColorId,
) -> [Primitive; 2] {
    let [band, mut text] = note_with_band(x, cy, note, None);
    if let Primitive::Text(t) = &mut text {
        t.fill = Some(color);
    }
    [band, text]
}

/// A row's note at `x` and the band under it. The band takes the note's width
/// from the same estimate the chart's width does, so it adds no width.
fn note_with_band(x: f64, cy: f64, note: &str, state: Option<BarState>) -> [Primitive; 2] {
    let width = text_width_weighted_px(note, GRID_LABEL_FONT_PX, None);
    let height = GRID_LABEL_FONT_PX + 2.0 * NOTE_BAND_PAD_PX;
    [
        Primitive::Rect(RectPrim {
            x: x - NOTE_BAND_PAD_PX,
            y: cy - height / 2.0,
            width: width + 2.0 * NOTE_BAND_PAD_PX,
            height,
            fill: ColorId::NoteBg,
            rx: Some(NOTE_BAND_PAD_PX),
            semantic: RectSemantic::NoteBackground,
        }),
        Primitive::Text(TextPrim {
            x,
            y: cy,
            content: note.to_string(),
            fill: Some(match state {
                Some(BarState::Warn) => ColorId::WarnStroke,
                _ => ColorId::Note,
            }),
            font_size: Some(GRID_LABEL_FONT_PX),
            font_weight: None,
            anchor: None,
            baseline: TextBaseline::Middle,
            semantic: TextSemantic::BarNote,
        }),
    ]
}

/// The furthest right a task row's diamond or note reaches, with the right
/// padding past it.
fn marks_right_edge(
    tasks: &[GanttTask],
    rows: Option<&[GanttRow]>,
    epoch: NaiveDate,
    axis: &XAxis,
    view_days: Option<i64>,
    bar_h: f64,
) -> f64 {
    let Some(rows) = rows else {
        return 0.0;
    };
    let mut by_id: HashMap<&str, &GanttTask> = HashMap::new();
    for t in tasks {
        by_id.entry(t.id.as_str()).or_insert(t);
    }
    rows.iter()
        .filter_map(|r| match r {
            GanttRow::Task(row) => Some((row, *by_id.get(row.task_id.as_str())?)),
            GanttRow::Group { .. } => None,
        })
        .map(|(row, task)| {
            let g = MarkGeometry::of(task, row, axis, epoch, view_days, bar_h);
            let diamond = g.diamond_cx.map_or(0.0, |c| c + HARD_DEADLINE_HALF_PX);
            // A task wholly outside a view: its note only before it, right of
            // the mark at the view's first day.
            let note_x = match Placement::of(task, Some(row), epoch, view_days) {
                Placement::Shown(_) => Some(g.note_x),
                placement @ Placement::Before(day) => view_days.map(|days| {
                    let mark = outside_mark(&placement, day, axis, days, 0.0, Some(row));
                    outside_note_x(&mark, &g, row.note.as_deref().unwrap_or(""))
                }),
                Placement::After(_) => None,
            };
            let note = match (note_x, row.note.as_deref()) {
                (Some(x), Some(n)) => text_right_edge(x, None, n, GRID_LABEL_FONT_PX, None),
                _ => 0.0,
            };
            diamond.max(note) + CHART_RIGHT_PADDING_PX
        })
        .fold(0.0, f64::max)
}

/// The fill of a bar in `state`; no state is the fill before states existed.
fn bar_fill_color(state: Option<BarState>) -> ColorId {
    match state {
        None | Some(BarState::Normal) => ColorId::BarBg,
        Some(BarState::Done) => ColorId::DoneBg,
        Some(BarState::Warn) => ColorId::WarnBg,
    }
}

/// `tasks` less those whose row has a colour, when such rows draw no percent
/// label: their labels hold up no width.
fn without_hidden_percent(
    tasks: Vec<GanttTask>,
    rows: Option<&[GanttRow]>,
    options: &ChartOptions,
) -> Vec<GanttTask> {
    if options.row_color_percent != RowColorPercent::Hidden {
        return tasks;
    }
    let Some(rows) = rows else {
        return tasks;
    };
    let colored: std::collections::HashSet<&str> = rows
        .iter()
        .filter_map(|r| match r {
            GanttRow::Task(t) if row_color_value(t).is_some() => Some(t.task_id.as_str()),
            _ => None,
        })
        .collect();
    if colored.is_empty() {
        return tasks;
    }
    tasks
        .into_iter()
        .filter(|t| !colored.contains(t.id.as_str()))
        .collect()
}

/// A task row's colour when it is one the chart may write: the Wasm entry
/// points refuse any other, and here a native caller's is drawn as none.
fn row_color_value(row: &TaskRow) -> Option<&str> {
    row.color
        .as_deref()
        .filter(|c| crate::css_color::is_css_color(c))
}

/// The colours a chart's task rows give their bars. The `n`th distinct colour,
/// in row order, is `ColorId::Row(n)`; it is added to the end of the standard
/// palette, so a chart with no coloured row has the standard palette as it is.
struct RowColors {
    /// The colour of each row of the caller's list, by row index.
    by_row: Vec<Option<ColorId>>,
    entries: Vec<(ColorId, String)>,
}

impl RowColors {
    fn of(rows: Option<&[GanttRow]>) -> Self {
        let mut by_row = Vec::new();
        let mut entries: Vec<(ColorId, String)> = Vec::new();
        let mut index_of: HashMap<&str, ColorId> = HashMap::new();
        for row in rows.unwrap_or(&[]) {
            let color = match row {
                GanttRow::Task(t) => row_color_value(t),
                GanttRow::Group { .. } => None,
            };
            let id = color.and_then(|c| {
                if let Some(id) = index_of.get(c) {
                    return Some(*id);
                }
                if entries.len() >= MAX_ROW_COLORS {
                    return None;
                }
                let id = ColorId::Row(entries.len() as u16);
                index_of.insert(c, id);
                entries.push((id, c.to_string()));
                Some(id)
            });
            by_row.push(id);
        }
        Self { by_row, entries }
    }

    fn of_slot(&self, slot: &super::rows::Slot) -> Option<ColorId> {
        self.by_row.get(slot.row?).copied().flatten()
    }

    fn palette(&self) -> Palette {
        let mut palette = Palette::standard();
        palette.colors.extend(self.entries.iter().cloned());
        palette
    }
}

/// What `colored_bar` draws a bar from.
struct ColoredBar {
    x: f64,
    y: f64,
    w: f64,
    prog_w: f64,
    bar_h: f64,
    /// The bottom of the bar's row, which the progress line stays inside.
    slot_bottom: f64,
    color: ColorId,
    state: Option<BarState>,
    tier: ProgressTier,
    progress: RowColorProgress,
}

/// A bar a task row gives a colour (docs/design/row-bar-color.md, 4.1 and 4.2):
/// the colour shaded by the progress, or whole with the progress as a line
/// under it, and always an outline in the state's colour.
fn colored_bar(b: ColoredBar) -> Vec<Primitive> {
    let ColoredBar {
        x,
        y,
        w,
        prog_w,
        bar_h,
        slot_bottom,
        color,
        state,
        tier,
        progress,
    } = b;
    let mut out = Vec::new();
    match progress {
        RowColorProgress::Shade => {
            out.push(Primitive::Rect(RectPrim {
                x,
                y,
                width: w,
                height: bar_h,
                fill: color,
                rx: Some(BAR_CORNER_RADIUS_PX),
                semantic: RectSemantic::ColoredBarRest,
            }));
            if prog_w > 0.0 {
                out.push(Primitive::RoundRect(RoundRectPrim {
                    x,
                    y,
                    width: prog_w,
                    height: bar_h,
                    fill: color,
                    rx: BAR_CORNER_RADIUS_PX,
                    tier,
                    semantic: RoundRectSemantic::BarProgress,
                }));
            }
        }
        RowColorProgress::Line => {
            out.push(Primitive::Rect(RectPrim {
                x,
                y,
                width: w,
                height: bar_h,
                fill: color,
                rx: Some(BAR_CORNER_RADIUS_PX),
                semantic: RectSemantic::BarBackground,
            }));
            // Under the bar, kept inside its row; a row with no room under
            // the bar has the line over the bar's foot.
            let line_y = (y + bar_h + ROW_PROGRESS_LINE_GAP_PX)
                .min(slot_bottom - ROW_PROGRESS_LINE_PX)
                .max(y);
            out.push(Primitive::Rect(RectPrim {
                x,
                y: line_y,
                width: w,
                height: ROW_PROGRESS_LINE_PX,
                fill: ColorId::Grid,
                rx: None,
                semantic: RectSemantic::RowProgressTrack,
            }));
            if prog_w > 0.0 {
                out.push(Primitive::Rect(RectPrim {
                    x,
                    y: line_y,
                    width: prog_w,
                    height: ROW_PROGRESS_LINE_PX,
                    fill: outline_color(state),
                    rx: None,
                    semantic: RectSemantic::RowProgress,
                }));
            }
        }
    }
    out.push(Primitive::Path(PathPrim {
        d: rounded_rect_path(x, y, w, bar_h, BAR_CORNER_RADIUS_PX),
        stroke: outline_color(state),
        stroke_width: 1.0,
        semantic: PathSemantic::BarOutline,
    }));
    out
}

/// The outline of a bar in `state`, and the colour of a dot.
fn outline_color(state: Option<BarState>) -> ColorId {
    match state {
        None | Some(BarState::Normal) => ColorId::BarStroke,
        Some(BarState::Done) => ColorId::DoneStroke,
        Some(BarState::Warn) => ColorId::WarnStroke,
    }
}

/// A rounded rectangle as an SVG path, for an outline drawn over a bar.
fn rounded_rect_path(x: f64, y: f64, w: f64, h: f64, r: f64) -> String {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let n = -r;
    format!(
        "M {x0} {y} H {x1} a {r} {r} 0 0 1 {r} {r} V {y1} a {r} {r} 0 0 1 {n} {r} H {x0} a {r} {r} 0 0 1 {n} {n} V {y0} a {r} {r} 0 0 1 {r} {n} Z",
        x0 = x + r,
        x1 = x + w - r,
        y0 = y + r,
        y1 = y + h - r,
    )
}

/// Where a day sits across the chart: after the title column, `px_per_day`
/// for each day from the epoch. Every x the chart draws is read from here.
#[derive(Debug, Clone, Copy)]
pub(crate) struct XAxis {
    pub label_w: f64,
    pub px_per_day: f64,
}

impl XAxis {
    pub fn of(options: &ChartOptions) -> Self {
        Self {
            label_w: label_width(options.row_labels, options.bar_height.unwrap_or(BAR_H)),
            px_per_day: options.px_per_day.unwrap_or(PX_PER_DAY),
        }
    }

    /// The x of a point `days` days after the epoch.
    pub fn x(&self, days: f64) -> f64 {
        self.label_w + days * self.px_per_day
    }

    /// The x of the start of `day`.
    pub fn day_x(&self, epoch: NaiveDate, day: NaiveDate) -> f64 {
        self.x((day - epoch).num_days() as f64)
    }

    /// The width of `days` days.
    pub fn len(&self, days: f64) -> f64 {
        days * self.px_per_day
    }
}

/// How wide the title column is: `LABEL_W` with the row labels shown, and with
/// them hidden only the room a task on the first day needs: the left half of a
/// milestone's diamond, half the bar's height (`HIDDEN_LABELS_LEFT_PX` for the
/// default bar), and the head of an edge into the task, which a bar lower than
/// 12 would cut (`HIDDEN_LABELS_MIN_LEFT_PX`). Every x the chart draws starts
/// from this.
///
/// With the labels shown the column is `LABEL_W` unless half the bar is wider,
/// so a first-day diamond of a bar taller than `2 * LABEL_W` is not cut at the
/// left either. The larger of the two, not their sum: the column only grows
/// for a bar that would otherwise be cut, and every other chart keeps its x.
pub(crate) fn label_width(row_labels: LabelMode, bar_h: f64) -> f64 {
    match row_labels {
        LabelMode::Shown => LABEL_W.max(bar_h / 2.0),
        LabelMode::Hidden => (bar_h / 2.0).max(HIDDEN_LABELS_MIN_LEFT_PX),
    }
}

const GRID_LABEL_FONT_PX: f64 = 11.0;

/// The Mondays the grid draws, from the first one on or after `epoch` to the
/// last one within `total_days`. Every step is checked: an overflow stops the
/// grid instead of panicking.
fn grid_days(epoch: NaiveDate, total_days: i64) -> Vec<NaiveDate> {
    let mut d = epoch;
    while d.weekday() != Weekday::Mon {
        match d.checked_add_signed(Duration::days(1)) {
            Some(next) => d = next,
            None => break,
        }
    }
    let mut days = Vec::new();
    while (d - epoch).num_days() <= total_days {
        days.push(d);
        d = match d.checked_add_signed(Duration::weeks(1)) {
            Some(next) => next,
            None => break,
        };
    }
    days
}

fn grid_label(day: NaiveDate) -> String {
    format!("{}/{}", day.month(), day.day())
}

fn month_label(day: NaiveDate) -> String {
    format!("{}/{}", day.year(), day.month())
}

/// The days the grid of `scale` draws a line at: the Mondays for `Week`, the
/// first of each month (and the epoch, so the first month has its label) for
/// `Month`. `Day` draws the Monday lines and labels every day. The Mondays
/// reach the end of the span already (`grid_days` counts its last boundary);
/// the months go through `drawn_days`, so a milestone's day is in them.
fn grid_days_of(
    scale: Scale,
    epoch: NaiveDate,
    total_days: i64,
    drawn_days: i64,
) -> Vec<NaiveDate> {
    match scale {
        Scale::Week | Scale::Day => grid_days(epoch, total_days),
        Scale::Month => calendar_days(epoch, drawn_days)
            .filter(|d| d.day() == 1 || *d == epoch)
            .collect(),
    }
}

/// The label at a grid line of the `Week` or `Month` scale.
fn grid_text_of(
    axis: &XAxis,
    epoch: NaiveDate,
    day: NaiveDate,
    scale: Scale,
    header_h: f64,
) -> TextPrim {
    TextPrim {
        x: axis.day_x(epoch, day),
        y: header_h / 2.0 + 4.0,
        content: match scale {
            Scale::Month => month_label(day),
            _ => grid_label(day),
        },
        fill: Some(ColorId::GridLabel),
        font_size: Some(GRID_LABEL_FONT_PX),
        font_weight: None,
        anchor: None,
        baseline: TextBaseline::Auto,
        semantic: TextSemantic::GridLabel,
    }
}

/// The days the chart draws a column for, counted from the epoch. A bar's end
/// is the boundary after its last day, so `total_days` covers every bar; a
/// milestone sits on its day and ends where it starts, so a milestone on the
/// last day (or alone in the chart) would fall outside `total_days`. Its day
/// counts here, for the labels of each day, the months and the weekend bands.
fn drawn_days_of(tasks: &[GanttTask], epoch: NaiveDate, total_days: i64) -> i64 {
    tasks
        .iter()
        .filter(|t| is_zero_duration(t))
        .map(|t| t.start_days(epoch).floor() as i64 + 1)
        .fold(total_days, i64::max)
}

/// Every day from the epoch through `total_days` days, the days the chart
/// spans. Stops instead of panicking at the end of the calendar.
fn calendar_days(epoch: NaiveDate, total_days: i64) -> impl Iterator<Item = NaiveDate> {
    (0..total_days.max(0)).map_while(move |i| epoch.checked_add_signed(Duration::days(i)))
}

/// The header's height: `header_height_px` when the caller sets it, and
/// otherwise `DAY_SCALE_HEADER_H` for the `Day` scale, whose three tiers do
/// not fit `HEADER_H`, and `HEADER_H` for the others. The rows and the width
/// both read this, so the two cannot disagree on whether the month is drawn.
pub(crate) fn header_height_of(options: &ChartOptions) -> f64 {
    options.header_height.unwrap_or(match options.scale {
        Scale::Day => DAY_SCALE_HEADER_H,
        Scale::Week | Scale::Month => HEADER_H,
    })
}

/// The labels of the `Day` scale: over each day its number, under it the
/// weekday, and above the first day of each month (and the first day drawn)
/// `YYYY/M`. The month sits at the top, the number and weekday at the foot of
/// the header, so a taller header leaves its room in the middle.
///
/// A header the caller sets lower than `DAY_SCALE_HEADER_H` has no room for
/// the month above the day, so the month is left out rather than drawn over
/// the day: the day and weekday still read, two labels on top of each other
/// do not.
fn day_texts(
    axis: &XAxis,
    epoch: NaiveDate,
    total_days: i64,
    header_h: f64,
    options: &ChartOptions,
) -> Vec<TextPrim> {
    let mut out = Vec::new();
    for day in calendar_days(epoch, total_days) {
        let x = axis.day_x(epoch, day);
        let mid = x + axis.px_per_day / 2.0;
        let weekday = day.weekday().num_days_from_monday() as usize;
        let weekday_label = match &options.weekday_labels {
            Some(labels) => labels[weekday].clone(),
            None => DEFAULT_WEEKDAY_LABELS[weekday].to_string(),
        };
        if header_h >= DAY_SCALE_HEADER_H && (day == epoch || day.day() == 1) {
            out.push(TextPrim {
                x: x + 2.0,
                y: 12.0,
                content: month_label(day),
                fill: Some(ColorId::GridLabel),
                font_size: Some(GRID_LABEL_FONT_PX),
                font_weight: None,
                anchor: None,
                baseline: TextBaseline::Auto,
                semantic: TextSemantic::MonthLabel,
            });
        }
        out.push(TextPrim {
            x: mid,
            y: header_h - 16.0,
            content: day.day().to_string(),
            fill: Some(ColorId::DayNumber),
            font_size: Some(GRID_LABEL_FONT_PX),
            font_weight: None,
            anchor: Some(TextAnchor::Middle),
            baseline: TextBaseline::Auto,
            semantic: TextSemantic::DayNumber,
        });
        out.push(TextPrim {
            x: mid,
            y: header_h - 4.0,
            content: weekday_label,
            fill: Some(ColorId::GridLabel),
            font_size: Some(GRID_LABEL_FONT_PX),
            font_weight: None,
            anchor: Some(TextAnchor::Middle),
            baseline: TextBaseline::Auto,
            semantic: TextSemantic::Weekday,
        });
    }
    out
}

/// A task's percent label as it is drawn.
struct PercentLabel {
    x: f64,
    anchor: Option<TextAnchor>,
    fill: ColorId,
    content: String,
}

/// Where a task's percent label sits. A milestone's runs on to the right of the
/// diamond. A bar's sits inside the bar when it fits, and runs on past the bar's
/// end when it does not. Drawing and `labels_right_edge` both read this, so the
/// width cannot disagree with what is drawn.
fn percent_label(task: &GanttTask, epoch: NaiveDate, axis: &XAxis, bar_h: f64) -> PercentLabel {
    let x = axis.x(task.start_days(epoch));
    let content = format!("{}%", task.progress_pct.clamp(0, 100));
    if is_zero_duration(task) {
        // Clear of the diamond, whose half-width is half the bar drawn.
        return PercentLabel {
            x: x + bar_h / 2.0 + 6.0,
            anchor: None,
            fill: ColorId::ProgressTextOnBg,
            content,
        };
    }
    let w = axis.len(task_bar_width_days(task, epoch));
    let (x, anchor, fill) = progress_label_style(x, w, w * task.progress(), &content);
    PercentLabel {
        x,
        anchor: Some(anchor),
        fill,
        content,
    }
}

/// The right edge of the text estimate for a label drawn at `x` with `anchor`.
fn text_right_edge(
    x: f64,
    anchor: Option<TextAnchor>,
    content: &str,
    font_px: f64,
    weight: Option<u16>,
) -> f64 {
    let w = text_width_weighted_px(content, font_px, weight);
    match anchor {
        None | Some(TextAnchor::Start) => x + w,
        Some(TextAnchor::Middle) => x + w / 2.0,
        Some(TextAnchor::End) => x,
    }
}

/// The furthest right any label reaches, over all tasks and the grid. A label
/// that runs on past the end of the days, such as a percent label to the right of
/// a bar that ends on the last day, needs the width to reach it. The bars and the
/// lines stop at the last day and need nothing.
fn labels_right_edge(
    tasks: &[GanttTask],
    epoch: NaiveDate,
    total_days: i64,
    axis: &XAxis,
    options: &ChartOptions,
) -> f64 {
    // Hidden percent labels hold nothing up.
    let shown_tasks = match options.percent_labels {
        LabelMode::Shown => tasks,
        LabelMode::Hidden => &[],
    };
    let task_edges = shown_tasks.iter().map(|task| {
        let label = percent_label(task, epoch, axis, options.bar_height.unwrap_or(BAR_H));
        text_right_edge(
            label.x,
            label.anchor,
            &label.content,
            PROGRESS_LABEL_FONT_PX,
            Some(PROGRESS_LABEL_FONT_WEIGHT),
        )
    });
    // The grid's labels, read from what the grid draws so the two cannot differ.
    // The header's height moves no label sideways, but it decides whether the
    // `Day` scale draws its months, so that scale reads the height drawn.
    let drawn_days = chart_drawn_days(tasks, epoch, total_days, options);
    let grid_texts: Vec<TextPrim> = match options.scale {
        Scale::Week | Scale::Month => {
            grid_days_in(options.scale, epoch, total_days, drawn_days, options)
                .into_iter()
                .map(|day| grid_text_of(axis, epoch, day, options.scale, HEADER_H))
                .collect()
        }
        Scale::Day => day_texts(axis, epoch, drawn_days, header_height_of(options), options),
    };
    let grid = grid_texts
        .iter()
        .map(|t| text_right_edge(t.x, t.anchor, &t.content, GRID_LABEL_FONT_PX, None));
    task_edges.chain(grid).fold(0.0, f64::max)
}

fn progress_label_style(x: f64, w: f64, prog_w: f64, label: &str) -> (f64, TextAnchor, ColorId) {
    let approx_text_w = label.len() as f64 * 6.5;
    if w >= approx_text_w + 8.0 {
        let on_fg = prog_w >= w * 0.45;
        let fill = if on_fg {
            ColorId::ProgressTextOnFg
        } else {
            ColorId::ProgressTextOnBg
        };
        (x + w / 2.0, TextAnchor::Middle, fill)
    } else {
        (
            x + w.max(0.0) + 4.0,
            TextAnchor::Start,
            ColorId::ProgressTextOnBg,
        )
    }
}

/// The legend: the progress-line sample, then one swatch per tier.
fn legend_layer(chart_h: f64, legend: &LegendLayout, label_w: f64) -> Layer {
    let legend_y1 = chart_h - LEGEND_H + 14.0;
    let legend_x = label_w + LEGEND_LEFT_PAD_PX;
    let legend_y2 = chart_h - CHART_BOTTOM_PADDING_PX;
    let sw = LEGEND_SWATCH_PX;

    let mut legend_prims = vec![Primitive::Group(GroupPrim {
        task_id: None,
        tooltip: None,
        bbox: BBox {
            x: legend_x,
            y: legend_y1 - 4.0,
            width: legend.progress_width,
            height: 20.0,
        },
        children: vec![
            Primitive::Line(LinePrim {
                x1: legend_x,
                y1: legend_y1,
                x2: legend_x + LEGEND_LINE_SAMPLE_W_PX,
                y2: legend_y1,
                stroke: ColorId::Progress,
                stroke_width: PROGRESS_LINE_STROKE_W,
                stroke_dash: Some(PROGRESS_LINE_DASH.to_string()),
                semantic: LineSemantic::LegendProgressLine,
            }),
            Primitive::Text(TextPrim {
                x: legend_x + LEGEND_LINE_SAMPLE_W_PX + LEGEND_LINE_TEXT_GAP_PX,
                y: legend_y1 + 4.0,
                content: PROGRESS_LABEL.to_string(),
                fill: Some(ColorId::GridLabel),
                font_size: Some(LEGEND_PROGRESS_FONT_PX),
                font_weight: None,
                anchor: None,
                baseline: TextBaseline::Middle,
                semantic: TextSemantic::LegendProgress,
            }),
        ],
    })];

    let mut tier_children = Vec::new();
    let mut lx = legend_x;
    for (tier, label) in TIER_ITEMS {
        tier_children.push(Primitive::Rect(RectPrim {
            x: lx,
            y: legend_y2 - sw / 2.0,
            width: sw,
            height: sw,
            fill: tier_fill_color(tier),
            rx: Some(2.0),
            semantic: RectSemantic::LegendSwatch,
        }));
        lx += sw + LEGEND_SWATCH_GAP_PX;
        tier_children.push(Primitive::Text(TextPrim {
            x: lx,
            y: legend_y2 + 3.0,
            content: label.to_string(),
            fill: Some(ColorId::GridLabel),
            font_size: Some(LEGEND_TIER_FONT_PX),
            font_weight: None,
            anchor: None,
            baseline: TextBaseline::Middle,
            semantic: TextSemantic::LegendTier,
        }));
        // Advance by the label's estimated width, not by `label.len()`: that is
        // the UTF-8 byte count, three per Japanese glyph, and it pushed the row
        // far past the viewBox (issue #28).
        lx += text_width_px(label, LEGEND_TIER_FONT_PX) + LEGEND_ITEM_GAP_PX;
    }
    legend_prims.push(Primitive::Group(GroupPrim {
        task_id: None,
        tooltip: None,
        bbox: BBox {
            x: legend_x,
            y: legend_y2 - sw,
            width: legend.tier_width,
            height: sw + 6.0,
        },
        children: tier_children,
    }));
    Layer {
        kind: LayerKind::Legend,
        primitives: legend_prims,
    }
}

/// How wide the legend's two rows are, measured from `legend_x`. They depend on
/// the text only, never on the chart, so the chart width can be raised to hold
/// them before anything is laid out.
struct LegendLayout {
    /// The dashed sample, the gap, and the progress-line caption.
    progress_width: f64,
    /// The five tier swatches with their captions, up to the last caption's end.
    tier_width: f64,
    /// The wider of the two rows.
    width: f64,
}

fn legend_layout() -> LegendLayout {
    let progress_width = LEGEND_LINE_SAMPLE_W_PX
        + LEGEND_LINE_TEXT_GAP_PX
        + text_width_px(PROGRESS_LABEL, LEGEND_PROGRESS_FONT_PX);
    let mut tier_width = 0.0;
    for (_, label) in TIER_ITEMS {
        tier_width += LEGEND_SWATCH_PX
            + LEGEND_SWATCH_GAP_PX
            + text_width_px(label, LEGEND_TIER_FONT_PX)
            + LEGEND_ITEM_GAP_PX;
    }
    // The advance after the last caption is a gap to nothing.
    tier_width -= LEGEND_ITEM_GAP_PX;
    LegendLayout {
        progress_width,
        tier_width,
        width: progress_width.max(tier_width),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display_list::text_metrics::glyph_em;
    use crate::graph::{GanttDep, GanttGraph};

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn graph_of(titles: &[&str], days: i64) -> GanttGraph {
        let start = date(2026, 6, 1);
        GanttGraph {
            tasks: titles
                .iter()
                .enumerate()
                .map(|(i, t)| GanttTask {
                    id: format!("t{i}"),
                    title: (*t).to_string(),
                    progress_pct: 50,
                    start,
                    end: Some(start + Duration::days(days)),
                })
                .collect(),
            deps: Vec::<GanttDep>::new(),
        }
    }

    fn legend_prims(list: &DisplayList) -> Vec<&Primitive> {
        fn walk<'a>(p: &'a Primitive, out: &mut Vec<&'a Primitive>) {
            match p {
                Primitive::Group(g) => g.children.iter().for_each(|c| walk(c, out)),
                other => out.push(other),
            }
        }
        let mut out = Vec::new();
        for layer in list.layers.iter().filter(|l| l.kind == LayerKind::Legend) {
            layer.primitives.iter().for_each(|p| walk(p, &mut out));
        }
        out
    }

    /// 凡例のどの部品の右端も viewBox の中に収まる。
    fn assert_legend_inside(list: &DisplayList) {
        let width = list.viewport.width;
        for p in legend_prims(list) {
            let right = match p {
                Primitive::Rect(r) => r.x + r.width,
                Primitive::Line(l) => l.x1.max(l.x2),
                Primitive::Text(t) => {
                    t.x + text_width_px(&t.content, t.font_size.unwrap_or(DEFAULT_FONT_SIZE_PX))
                }
                _ => continue,
            };
            assert!(
                right <= width,
                "legend part ends at {right}, viewBox is {width}"
            );
        }
    }

    #[test]
    fn legend_stays_inside_the_viewbox_for_short_spans() {
        for days in [0, 1, 2, 4, 7, 14, 60] {
            let g = graph_of(&["a"], days);
            let list = build_display_list(&g, date(2026, 6, 1), &ChartOptions::default());
            assert_legend_inside(&list);
        }
    }

    #[test]
    fn a_wide_chart_is_not_widened_by_the_legend() {
        let g = graph_of(&["a"], 60);
        let list = build_display_list(&g, date(2026, 6, 1), &ChartOptions::default());
        assert_eq!(list.viewport.width, chart_width(60.0));
    }

    #[test]
    fn a_short_chart_is_widened_to_hold_the_legend() {
        let g = graph_of(&["a"], 2);
        let list = build_display_list(&g, date(2026, 6, 1), &ChartOptions::default());
        assert!(list.viewport.width > chart_width(2.0));
        // 背景の見出し帯も同じ幅まで伸びる。
        let header_right = list
            .layers
            .iter()
            .filter(|l| l.kind == LayerKind::Background)
            .flat_map(|l| l.primitives.iter())
            .find_map(|p| match p {
                Primitive::Rect(r) => Some(r.x + r.width),
                _ => None,
            })
            .unwrap();
        assert_eq!(header_right, list.viewport.width);
    }

    #[test]
    fn legend_advance_is_not_the_utf8_byte_count() {
        let w = legend_layout().tier_width;
        // 旧実装は五つの見出しで約 319px 進めた。字数で数えれば 171px になる。
        assert!(w < 200.0, "tier row is {w}px wide");
    }

    fn row_label_texts(list: &DisplayList) -> Vec<&TextPrim> {
        let mut out = Vec::new();
        for layer in list.layers.iter().filter(|l| l.kind == LayerKind::Bars) {
            for p in &layer.primitives {
                if let Primitive::Group(g) = p {
                    for c in &g.children {
                        if let Primitive::Text(t) = c {
                            if t.semantic == TextSemantic::RowLabel {
                                out.push(t);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    #[test]
    fn row_labels_fit_the_label_column() {
        let titles = [
            "とても長い題名のタスクでどこまで表示されるかを確かめるための題",
            "DBスキーマ変更とマイグレーション手順の整備",
            "APIのレート制限を設計する",
            "Refactor the authentication middleware to support multiple providers",
            "WWWWWWWWWWWWWWWWWWWW",
            "短い",
        ];
        let g = graph_of(&titles, 8);
        let list = build_display_list(&g, date(2026, 6, 1), &ChartOptions::default());
        for t in row_label_texts(&list) {
            let w = text_width_px(&t.content, DEFAULT_FONT_SIZE_PX);
            // anchor は End。左端は x - w。0 を割ると頭の字が消える。
            assert!(
                t.x - w >= ROW_LABEL_LEFT_MARGIN_PX - 1e-9,
                "{:?}: left edge {}",
                t.content,
                t.x - w
            );
        }
    }

    /// 切り詰めと同じ見積もり（`text_width_px`）で左端を検めると、見積もりが外れた時に
    /// 切り詰めも検めも同じだけ外れ、試験が通ったまま実際の図がはみ出す。
    /// そこで、曖昧幅の字を含む題は、見積もりを使わずに全角 1 字を `DEFAULT_FONT_SIZE_PX` と置いて検める。
    /// これらの字は日本語の字体で全角に描かれるので、この置き方が実際の幅の上限になる。
    /// 字体の実測は wasm の中では取れず、この検めも実測ではない。
    #[test]
    fn row_labels_with_ambiguous_width_glyphs_fit_without_the_estimate() {
        let titles = [
            "①②③④⑤⑥⑦⑧⑨⑩",
            "※要確認",
            "→ 次工程",
            "■ 設計",
            "①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮⑯⑰⑱⑲⑳",
            "→→→→→→→→→→→→→→→→→→→→",
            "※※※※※※※※※※※※※※※※※※※※",
            "± × ÷ ° § ± × ÷ ° § ± × ÷ ° §",
        ];
        let g = graph_of(&titles, 8);
        let list = build_display_list(&g, date(2026, 6, 1), &ChartOptions::default());
        let labels = row_label_texts(&list);
        assert_eq!(labels.len(), titles.len());
        for t in labels {
            // 字の数 × 全角。半角の空白だけは 0.3 とする（空白は全角にならぬ字体が無い）。
            let w: f64 = t
                .content
                .chars()
                .map(|c| if c == ' ' { 0.3 } else { 1.0 } * DEFAULT_FONT_SIZE_PX)
                .sum();
            assert!(
                t.x - w >= ROW_LABEL_LEFT_MARGIN_PX - 1e-9,
                "{:?}: left edge {}",
                t.content,
                t.x - w
            );
        }
    }

    /// 検め手の挙げた例が、切られる位置も含めて意図の通りに収まる。
    /// 期待は `text_width_px` を通さず、文字列で直に書く。
    #[test]
    fn ambiguous_width_titles_are_cut_where_they_are_expected() {
        let titles = [
            "①②③④⑤⑥⑦⑧⑨⑩",
            "※要確認",
            "→ 次工程",
            "■ 設計",
            "①②③④⑤⑥⑦⑧⑨⑩⑪⑫",
        ];
        let g = graph_of(&titles, 8);
        let list = build_display_list(&g, date(2026, 6, 1), &ChartOptions::default());
        let labels: Vec<String> = row_label_texts(&list)
            .iter()
            .map(|t| t.content.clone())
            .collect();
        // 112px は全角 9 字分。10 字の ①..⑩ は 8 字と … に切られる。
        assert_eq!(
            labels,
            vec!["①②③④⑤⑥⑦⑧…", "※要確認", "→ 次工程", "■ 設計", "①②③④⑤⑥⑦⑧…",]
        );
    }

    /// 凡例の文言は固定の字面で、使う手が差し替えられない。
    /// どの字も全角に数えられ、曖昧幅の字は含まれない。
    /// 文言を書き換えて曖昧幅や比例幅の字を入れた時に、気づけるようにする。
    #[test]
    fn legend_captions_are_all_full_width_glyphs() {
        let captions =
            std::iter::once(PROGRESS_LABEL).chain(TIER_ITEMS.iter().map(|(_, label)| *label));
        for caption in captions {
            for c in caption.chars() {
                assert_eq!(glyph_em(c), 1.0, "{caption:?}: U+{:04X} {c}", c as u32);
            }
        }
    }

    #[test]
    fn a_title_that_fits_is_not_touched() {
        let g = graph_of(&["短い", "Design"], 8);
        let list = build_display_list(&g, date(2026, 6, 1), &ChartOptions::default());
        let labels: Vec<&str> = row_label_texts(&list)
            .iter()
            .map(|t| t.content.as_str())
            .collect();
        assert_eq!(labels, vec!["短い", "Design"]);
    }

    #[test]
    fn a_cut_title_ends_with_an_ellipsis_and_keeps_its_head() {
        let g = graph_of(&["とても長い題名のタスクでどこまで表示されるか"], 8);
        let list = build_display_list(&g, date(2026, 6, 1), &ChartOptions::default());
        let label = &row_label_texts(&list)[0].content;
        assert!(label.starts_with("とても長い"), "{label}");
        assert!(label.ends_with('…'));
    }
}

#[cfg(test)]
mod split_tests {
    //! (4) 最後のまっすぐな区間が矢じりの長さ（4px）より短い時、切る所はその区間の始まりに留まる
    //! （docs/design/dep-routing.md、3.4）。

    use super::*;

    #[test]
    fn a_short_last_run_is_cut_at_its_start() {
        // A corner of 3px (half the 6px last leg) leaves a last run from x 3
        // to the tip at 6: 3px, shorter than the arrow.
        let (line, head) = split_route(&[(0.0, 0.0), (0.0, 10.0), (6.0, 10.0)], true);
        assert!(line.ends_with(" L 3 10"), "{line}");
        assert!(head.starts_with("M 3 10 L 6 10 "), "{head}");
        // A long last run is cut an arrow back from the tip.
        let (line, head) = split_route(&[(0.0, 0.0), (0.0, 10.0), (40.0, 10.0)], true);
        assert!(line.ends_with(" L 36 10"), "{line}");
        assert!(head.starts_with("M 36 10 L 40 10 "), "{head}");
    }

    #[test]
    fn a_plain_edge_s_short_last_run_is_cut_at_its_start() {
        let end = PlainEnd {
            prefix: "M 0 0".to_string(),
            run_x: 5.0,
            end_x: 7.0,
            end_y: 10.0,
        };
        assert_eq!(end.cut_x(), 5.0);
        assert!(end.line_d().ends_with(" L 5 10"));
        assert!(end.head_d().starts_with("M 5 10 L 7 10 "));
    }

    #[test]
    fn a_run_going_left_is_cut_right_of_its_tip() {
        // In from the chart's right edge: one run left into the tip at 10.
        let (line, head) = split_route(&[(40.0, 5.0), (10.0, 5.0)], false);
        assert_eq!(line, "M 40 5 L 14 5");
        assert_eq!(head, "M 14 5 L 10 5 M 14 1 L 10 5 L 14 9");
        // A run shorter than the arrow is cut at its start.
        let (line, head) = split_route(&[(12.0, 5.0), (10.0, 5.0)], false);
        assert_eq!(line, "M 12 5 L 12 5");
        assert!(head.starts_with("M 12 5 L 10 5 M 14 1 "), "{head}");
    }

    #[test]
    fn a_head_points_the_way_it_is_given_however_short_its_run() {
        // In from the left edge to a tip 2 left of it (a milestone on the
        // chart's first day): the head still points right, and the cut stays
        // at the tip, not past it.
        let (line, head) = split_route(&[(120.0, 50.0), (118.0, 50.0)], true);
        assert_eq!(line, "M 120 50 L 118 50");
        assert_eq!(head, "M 118 50 L 118 50 M 114 46 L 118 50 L 114 54");
        // In from the right edge to a tip right of it: points left.
        let (_, head) = split_route(&[(300.0, 50.0), (302.0, 50.0)], false);
        assert_eq!(head, "M 302 50 L 302 50 M 306 46 L 302 50 L 306 54");
    }
}
