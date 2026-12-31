//! 依存の辺の束ね・強調・絞りが、窓・隠した行・注記・行の点・層の順でも設計どおりに効くこと。
//! 設計書 docs/design/dep-routing.md の 3.2・3.4・3.6・3.8 にあたる。

use koyori_arc_core::{
    build_display_list_with_rows, render_svg, ChartOptions, DepFilter, DisplayList, GanttDep,
    GanttGraph, GanttRow, GanttTask, LayerKind, PathSemantic, Primitive, ScrollViewport,
};

fn s(json: &str) -> Option<String> {
    Some(json.to_string())
}

fn list(tasks: &str, deps: &str, rows: Option<&str>, options: ChartOptions) -> DisplayList {
    let tasks: Vec<GanttTask> = serde_json::from_str(tasks).unwrap();
    let deps: Vec<GanttDep> = serde_json::from_str(deps).unwrap();
    let rows: Option<Vec<GanttRow>> = rows.map(|r| serde_json::from_str(r).unwrap());
    let epoch = tasks.iter().map(|t| t.start).min().unwrap();
    let graph = GanttGraph { tasks, deps };
    build_display_list_with_rows(&graph, rows.as_deref(), epoch, &options)
}

/// The edge paths in drawing order, with their semantics.
fn edge_paths(list: &DisplayList) -> Vec<(String, PathSemantic)> {
    list.layers
        .iter()
        .filter(|l| matches!(l.kind, LayerKind::DependencyLinks | LayerKind::Dependencies))
        .flat_map(|l| l.primitives.iter())
        .filter_map(|p| match p {
            Primitive::Path(p) | Primitive::FlatPath(p) => Some((p.d.clone(), p.semantic)),
            _ => None,
        })
        .collect()
}

/// The x and y a path starts at: the top of its trunk.
fn start_of(d: &str) -> (f64, f64) {
    let mut it = d.split_whitespace();
    assert_eq!(it.next(), Some("M"));
    (
        it.next().unwrap().parse().unwrap(),
        it.next().unwrap().parse().unwrap(),
    )
}

// 一、窓を変えても幹の x が変わらぬ（f8e0a978・2d9dd8b7）

/// `t0` and `t1` (rows 0 and 1) end on the same day; `t0` blocks row 20 and
/// `t1` row 50, both straight in. The rows are given, so the layout keeps the
/// tasks in this order.
fn tall_chart() -> (String, String, String) {
    let mut tasks = vec![
        r#"{"id":"t0","title":"T0","progress_pct":0,"start":"2026-06-01","end":"2026-06-05"}"#
            .to_string(),
        r#"{"id":"t1","title":"T1","progress_pct":0,"start":"2026-06-02","end":"2026-06-05"}"#
            .to_string(),
    ];
    for n in 2..=50 {
        tasks.push(format!(
            r#"{{"id":"f{n}","title":"F{n}","progress_pct":0,"start":"2026-06-10","end":"2026-06-12"}}"#
        ));
    }
    let deps = r#"[
      {"blocker_task_id":"t0","blocked_task_id":"f20","state":"normal"},
      {"blocker_task_id":"t1","blocked_task_id":"f50","state":"normal"}
    ]"#;
    let mut rows = vec![
        r#"{"kind":"task","task_id":"t0"}"#.to_string(),
        r#"{"kind":"task","task_id":"t1"}"#.to_string(),
    ];
    for n in 2..=50 {
        rows.push(format!(r#"{{"kind":"task","task_id":"f{n}"}}"#));
    }
    (
        format!("[{}]", tasks.join(",")),
        deps.to_string(),
        format!("[{}]", rows.join(",")),
    )
}

/// Where each drawn trunk starts, `(y, x)`, in the order drawn.
fn trunk_starts(viewport: Option<ScrollViewport>) -> Vec<(f64, f64)> {
    let (tasks, deps, rows) = tall_chart();
    let l = list(
        &tasks,
        &deps,
        Some(&rows),
        ChartOptions {
            scroll_viewport: viewport,
            ..Default::default()
        },
    );
    edge_paths(&l)
        .iter()
        .map(|(d, _)| {
            let (x, y) = start_of(d);
            (y, x)
        })
        .collect()
}

#[test]
fn a_trunk_keeps_its_x_however_the_chart_scrolls() {
    // Without a window, `t1`'s trunk (the lower start) moves aside off `t0`'s.
    let whole = trunk_starts(None);
    assert_eq!(whole.len(), 2);
    let x_at = |y: f64| whole.iter().find(|(wy, _)| *wy == y).unwrap().1;
    assert_eq!(whole[0].1 - whole[1].1, 4.0, "{whole:?}");
    // Each trunk a window draws stands where the whole chart has it. Far down,
    // `t0`'s edge (rows 0 to 20) is outside the window and `t1`'s trunk stays.
    for scroll_y in [0.0, 600.0, 1200.0, 1800.0, 1900.0] {
        let drawn = trunk_starts(Some(ScrollViewport {
            scroll_y,
            client_height: 300.0,
        }));
        for (y, x) in drawn {
            assert_eq!(x, x_at(y), "scroll_y {scroll_y}");
        }
    }
}

#[test]
fn only_the_edges_in_the_window_are_drawn() {
    let (tasks, deps, rows) = tall_chart();
    let at = |scroll_y: f64| {
        edge_paths(&list(
            &tasks,
            &deps,
            Some(&rows),
            ChartOptions {
                scroll_viewport: Some(ScrollViewport {
                    scroll_y,
                    client_height: 300.0,
                }),
                ..Default::default()
            },
        ))
        .len()
    };
    // Both edges touch the top rows; far down, only `t1`'s (into row 50).
    assert_eq!(at(0.0), 2);
    assert_eq!(at(1900.0), 1);
}

// 二、行から隠した課題の強調は、強調なしと同じ（5bdf1438）

#[test]
fn a_highlighted_task_the_rows_leave_out_dims_nothing() {
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-03"},
      {"id":"b","title":"B","progress_pct":0,"start":"2026-06-01","end":"2026-06-03"},
      {"id":"c","title":"C","progress_pct":0,"start":"2026-06-05","end":"2026-06-07"}
    ]"#;
    let deps = r#"[{"blocker_task_id":"b","blocked_task_id":"c","state":"normal"}]"#;
    let rows = r#"[{"kind":"task","task_id":"b"},{"kind":"task","task_id":"c"}]"#;
    let highlighted = list(
        tasks,
        deps,
        Some(rows),
        ChartOptions {
            highlight_task_id: Some("a".to_string()),
            ..Default::default()
        },
    );
    let plain = list(tasks, deps, Some(rows), ChartOptions::default());
    assert_eq!(edge_paths(&highlighted), edge_paths(&plain));
    assert!(edge_paths(&highlighted)
        .iter()
        .all(|(_, sem)| *sem == PathSemantic::DependencyArrow));
}

// 三、絞りで消えた辺の注記は出ぬ（6e5f6584）

const NOTE_TASKS: &str = r#"[
  {"id":"p","title":"P","progress_pct":0,"start":"2026-06-01","end":"2026-06-05"},
  {"id":"q","title":"Q","progress_pct":0,"start":"2026-06-03","end":"2026-06-08"},
  {"id":"r","title":"R","progress_pct":0,"start":"2026-06-04","end":"2026-06-08"}
]"#;
const NOTE_DEPS: &str = r#"[
  {"blocker_task_id":"p","blocked_task_id":"q","state":"delayed","note":"P 待ち"},
  {"blocker_task_id":"p","blocked_task_id":"r","state":"normal","note":"R の注記"}
]"#;

fn note_svg(options: &str) -> String {
    render_svg(NOTE_TASKS, NOTE_DEPS, s(options), None)
}

#[test]
fn the_filter_draws_only_the_drawn_edges_notes() {
    let all = note_svg(r#"{"dep_filter":"all"}"#);
    assert!(all.contains("P 待ち") && all.contains("R の注記"), "{all}");
    let delayed = note_svg(r#"{"dep_filter":"delayed"}"#);
    assert!(delayed.contains("P 待ち"), "{delayed}");
    assert!(!delayed.contains("R の注記"), "{delayed}");
    let none = note_svg(r#"{"dep_filter":"selected"}"#);
    assert!(
        !none.contains("P 待ち") && !none.contains("R の注記"),
        "{none}"
    );
    let r_only = note_svg(r#"{"dep_filter":"selected","highlight_task_id":"r"}"#);
    assert!(
        r_only.contains("R の注記") && !r_only.contains("P 待ち"),
        "{r_only}"
    );
}

#[test]
fn the_filter_keeps_the_chart_as_wide_as_every_note_needs() {
    let width = |filter: DepFilter| {
        list(
            NOTE_TASKS,
            NOTE_DEPS,
            None,
            ChartOptions {
                dep_filter: filter,
                ..Default::default()
            },
        )
        .viewport
        .width
    };
    let all = width(DepFilter::All);
    assert_eq!(width(DepFilter::Delayed), all);
    assert_eq!(width(DepFilter::Selected), all);
}

// 四、行の点から出る回り込みの幹は、その日の欄の内で右へずれる（a1496689）

#[test]
fn a_detour_trunk_from_a_row_point_moves_right_inside_its_day() {
    // Two group rows' points on the same day, each blocking a task below that
    // starts before that day: both edges turn back round their rows, and
    // their trunks overlap from the second point down.
    let tasks = r#"[
      {"id":"b","title":"B","progress_pct":0,"start":"2026-06-04","end":"2026-06-12"},
      {"id":"c","title":"C","progress_pct":0,"start":"2026-06-03","end":"2026-06-12"}
    ]"#;
    let rows = r#"[{"kind":"group"},{"kind":"group"},{"kind":"task","task_id":"b"},
      {"kind":"task","task_id":"c"}]"#;
    let deps = r#"[
      {"blocker_task_id":"x","blocked_task_id":"c","state":"normal","blocker_at":{"row":0,"day":"2026-06-08"}},
      {"blocker_task_id":"y","blocked_task_id":"b","state":"normal","blocker_at":{"row":1,"day":"2026-06-08"}}
    ]"#;
    let paths = edge_paths(&list(tasks, deps, Some(rows), ChartOptions::default()));
    assert_eq!(paths.len(), 2, "{paths:?}");
    let (x0, y0) = start_of(&paths[0].0);
    let (x1, y1) = start_of(&paths[1].0);
    let (top, lower) = if y0 < y1 { (x0, x1) } else { (x1, x0) };
    assert_eq!(lower - top, 4.0, "{paths:?}");
}

// 五、強調した辺は、状態の指定の有無をまたいでも薄い辺の上に描く（cb49d13e）

#[test]
fn a_strong_edge_is_drawn_over_every_faint_one() {
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-05"},
      {"id":"b","title":"B","progress_pct":0,"start":"2026-06-01","end":"2026-06-05"},
      {"id":"x","title":"X","progress_pct":0,"start":"2026-06-08","end":"2026-06-10"}
    ]"#;
    // The delayed edge is styled (under the bars); the other has no state
    // (a plain edge, over the bars).
    let deps = r#"[
      {"blocker_task_id":"a","blocked_task_id":"x","state":"delayed"},
      {"blocker_task_id":"b","blocked_task_id":"x"}
    ]"#;
    let svg = render_svg(tasks, deps, s(r#"{"highlight_task_id":"a"}"#), None);
    let faint = svg.find(r#"stroke-opacity="0.25""#).expect("a faint edge");
    let strong = svg.find(r#"stroke-width="2.5""#).expect("a strong edge");
    assert!(faint < strong, "the faint edge comes first: {svg}");
}
