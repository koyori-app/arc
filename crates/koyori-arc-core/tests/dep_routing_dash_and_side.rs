//! 棒の無い終点で切る辺の、破線の線端と矢じりの向き。
//! 遅れの辺の破線は、入る先・切るかどうか・窓によらず同じに描く。
//! 矢じりは座標の大小でなく、入る側で向く。
//! 設計書 docs/design/dep-routing.md の 3.4 にあたる。

use koyori_arc_core::{
    build_display_list_with_rows, BackendOutput, ChartOptions, DepEmphasis, DisplayList, GanttDep,
    GanttGraph, GanttRow, GanttTask, LayerKind, Primitive, RenderBackend, ScrollViewport,
    SvgBackend, HEADER_H, ROW_H,
};

fn list(tasks: &str, deps: &str, rows: Option<&str>, options: ChartOptions) -> DisplayList {
    let tasks: Vec<GanttTask> = serde_json::from_str(tasks).unwrap();
    let deps: Vec<GanttDep> = serde_json::from_str(deps).unwrap();
    let rows: Option<Vec<GanttRow>> = rows.map(|r| serde_json::from_str(r).unwrap());
    let epoch = tasks.iter().map(|t| t.start).min().unwrap();
    let graph = GanttGraph { tasks, deps };
    build_display_list_with_rows(&graph, rows.as_deref(), epoch, &options)
}

fn svg_of(list: &DisplayList) -> String {
    match SvgBackend.render(list) {
        BackendOutput::Svg(s) => s,
        _ => unreachable!(),
    }
}

/// The `<path>` elements of the SVG drawn dashed.
fn dashed_paths(svg: &str) -> Vec<String> {
    svg.split("<path ")
        .skip(1)
        .map(|e| e[..e.find("/>").unwrap()].to_string())
        .filter(|e| e.contains("stroke-dasharray"))
        .collect()
}

/// a on row 0 blocks the bar b on row 10 and the milestone m on row 20; the
/// other rows are short tasks of their own.
fn three_rows(state: &str) -> (String, String, String) {
    let mut tasks = Vec::new();
    let mut rows = Vec::new();
    for i in 0..21 {
        tasks.push(match i {
            0 => r#"{"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"}"#.to_string(),
            10 => r#"{"id":"b","title":"B","progress_pct":0,"start":"2026-06-10","end":"2026-06-12"}"#.to_string(),
            20 => r#"{"id":"m","title":"M","progress_pct":0,"start":"2026-06-15","end":"2026-06-15"}"#.to_string(),
            _ => format!(r#"{{"id":"f{i}","title":"F","progress_pct":0,"start":"2026-06-01","end":"2026-06-02"}}"#),
        });
        let id = match i {
            0 => "a".to_string(),
            10 => "b".to_string(),
            20 => "m".to_string(),
            _ => format!("f{i}"),
        };
        rows.push(format!(r#"{{"kind":"task","task_id":"{id}"}}"#));
    }
    let deps = format!(
        r#"[{{"blocker_task_id":"a","blocked_task_id":"b","state":"{state}"}},
            {{"blocker_task_id":"a","blocked_task_id":"m","state":"{state}"}}]"#
    );
    (
        format!("[{}]", tasks.join(",")),
        deps,
        format!("[{}]", rows.join(",")),
    )
}

fn scrolled(scroll_y: f64) -> ChartOptions {
    ChartOptions {
        dep_emphasis: DepEmphasis::Tiered,
        scroll_viewport: Some(ScrollViewport {
            scroll_y,
            client_height: 400.0,
        }),
        ..ChartOptions::default()
    }
}

// 一、窓を動かしても、見えている遅れの辺の線端と破線は変わらない（b82e2777）

#[test]
fn a_delayed_edge_keeps_its_round_dashes_as_the_milestone_scrolls_in() {
    let (tasks, deps, rows) = three_rows("delayed");
    // 320: the milestone's row is below the window; 360: it comes in.
    for scroll_y in [320.0, 360.0] {
        let svg = svg_of(&list(&tasks, &deps, Some(&rows), scrolled(scroll_y)));
        let dashed = dashed_paths(&svg);
        assert!(
            !dashed.is_empty(),
            "the edge to b is in the window at {scroll_y}"
        );
        for el in &dashed {
            assert!(el.contains(r#"stroke-linecap="round""#), "{scroll_y}: {el}");
            assert!(el.contains(r#"stroke-dasharray="4,3""#), "{scroll_y}: {el}");
            assert!(el.contains(r#"stroke-width="2""#), "{scroll_y}: {el}");
        }
    }
}

#[test]
fn no_scroll_changes_the_ends_or_the_dashes_of_an_edge_in_view() {
    // The trunk and the branch into b, as a path's ends and dashes, at every
    // window that shows b's row: the same whether m's row is in it or not.
    let b_y = HEADER_H + 10.0 * ROW_H + ROW_H / 2.0;
    for state in ["delayed", "normal"] {
        let (tasks, deps, rows) = three_rows(state);
        let mut seen = Vec::new();
        for step in 0..=12 {
            let scroll_y = step as f64 * 40.0;
            let list = list(&tasks, &deps, Some(&rows), scrolled(scroll_y));
            let svg = svg_of(&list);
            for layer in list
                .layers
                .iter()
                .filter(|l| l.kind == LayerKind::DependencyLinks)
            {
                for p in &layer.primitives {
                    let (flat, d) = match p {
                        Primitive::Path(p) => (false, &p.d),
                        Primitive::FlatPath(p) => (true, &p.d),
                        _ => continue,
                    };
                    if !d.contains(&format!(" {b_y}")) {
                        continue;
                    }
                    let el = &svg[svg.find(&format!(r#"<path d="{d}""#)).unwrap()..];
                    let el = &el[..el.find("/>").unwrap()];
                    let cap = el.contains(r#"stroke-linecap="round""#);
                    let dash = el.contains("stroke-dasharray");
                    seen.push((scroll_y, flat, cap, dash));
                }
            }
        }
        assert!(
            seen.len() > 3,
            "{state}: b's edge is drawn in several windows: {seen:?}"
        );
        let first = (seen[0].1, seen[0].2, seen[0].3);
        for s in &seen {
            assert_eq!((s.1, s.2, s.3), first, "{state}: {seen:?}");
        }
        // A delayed edge is dashed with round ends; a solid one in a bundle
        // with a branch into a milestone has flat ends.
        assert_eq!(
            first,
            if state == "delayed" {
                (false, true, true)
            } else {
                (true, false, false)
            }
        );
    }
}

// 二、矢じりは入る側で向く。最初の日のマイルストーンへ左端から入る辺も右を向く（f5045ce6）

/// The head drawn over the bars into the only milestone on row `row`: its cut,
/// its tip and the x its arrow opens back to.
fn head_on_row(list: &DisplayList, row: usize) -> (f64, f64, f64) {
    let y = HEADER_H + row as f64 * ROW_H + ROW_H / 2.0;
    let heads: Vec<&str> = list
        .layers
        .iter()
        .filter(|l| l.kind == LayerKind::Dependencies)
        .flat_map(|l| l.primitives.iter())
        .filter_map(|p| p.as_path().map(|p| p.d.as_str()))
        .filter(|d| d.starts_with("M ") && d.split_whitespace().nth(2) == Some(&y.to_string()))
        .collect();
    assert_eq!(heads.len(), 1, "one head on row {row}: {heads:?}");
    let t: Vec<f64> = heads[0]
        .split_whitespace()
        .filter_map(|s| s.parse().ok())
        .collect();
    // M cut y L tip y M back y-4 L tip y L back y+4
    (t[0], t[2], t[4])
}

#[test]
fn an_edge_in_from_the_left_to_a_milestone_on_the_first_day_points_right() {
    let tasks = r#"[
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-01","end":"2026-06-01"},
      {"id":"n","title":"N","progress_pct":0,"start":"2026-06-05","end":"2026-06-05"}
    ]"#;
    let deps = r#"[
      {"blocker_task_id":"x","blocked_task_id":"m","state":"normal","blocker_at":{"edge":"start"}},
      {"blocker_task_id":"y","blocked_task_id":"n","state":"normal","blocker_at":{"edge":"start"}}
    ]"#;
    let list = list(tasks, deps, None, ChartOptions::default());
    let heads: Vec<String> = list
        .layers
        .iter()
        .filter(|l| l.kind == LayerKind::Dependencies)
        .flat_map(|l| l.primitives.iter())
        .filter_map(|p| p.as_path().map(|p| p.d.clone()))
        .collect();
    // The tip lies 2 left of the chart's left edge (120), on the diamond: the
    // head still points right, and the cut does not pass the tip.
    assert!(
        heads.contains(&"M 118 50 L 118 50 M 114 46 L 118 50 L 114 54".to_string()),
        "{heads:?}"
    );
    assert!(
        heads.contains(&"M 234 90 L 238 90 M 234 86 L 238 90 L 234 94".to_string()),
        "{heads:?}"
    );
}

#[test]
fn heads_into_milestones_on_the_first_and_last_days_point_away_from_the_side_they_come_in_from() {
    // m0 on the chart's first day, m1 on its last.
    let tasks = r#"[
      {"id":"m0","title":"M0","progress_pct":0,"start":"2026-06-01","end":"2026-06-01"},
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-03","end":"2026-06-08"},
      {"id":"m1","title":"M1","progress_pct":0,"start":"2026-06-10","end":"2026-06-10"}
    ]"#;
    for (to, row) in [("m0", 0usize), ("m1", 2)] {
        for side in ["start", "end"] {
            let deps = format!(
                r#"[{{"blocker_task_id":"x","blocked_task_id":"{to}","state":"normal","blocker_at":{{"edge":"{side}"}}}}]"#
            );
            let list = list(tasks, &deps, None, ChartOptions::default());
            let (cut, tip, back) = head_on_row(&list, row);
            if side == "start" {
                assert_eq!(back, tip - 4.0, "{to} {side}");
                assert!(cut <= tip && cut >= tip - 4.0, "{to} {side}: {cut} {tip}");
            } else {
                assert_eq!(back, tip + 4.0, "{to} {side}");
                assert!(cut >= tip && cut <= tip + 4.0, "{to} {side}: {cut} {tip}");
            }
        }
    }
}
