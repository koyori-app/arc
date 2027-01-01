//! 題の列を消した低い棒の図でも、最初の日の課題へ入る辺の矢じりが図の内に収まること。
//! 設計書 docs/design/labels-opt-out.md の 4.1 と docs/design/dep-routing.md の 3.4 にあたる。

use koyori_arc_core::{
    build_display_list, render_svg, ChartOptions, GanttGraph, GanttTask, LabelMode,
};

/// The `d` of every `<path>` the SVG draws.
fn paths(svg: &str) -> Vec<String> {
    svg.split("<path d=\"")
        .skip(1)
        .map(|e| e[..e.find('"').unwrap()].to_string())
        .collect()
}

/// The width the SVG declares.
fn width(svg: &str) -> f64 {
    let at = svg.find("width=\"").unwrap() + 7;
    svg[at..at + svg[at..].find('"').unwrap()].parse().unwrap()
}

/// Every x a path reaches: each point and control point, absolute or
/// relative, of the commands the chart writes (M L H V Q A, and m l h v a).
fn xs(d: &str) -> Vec<f64> {
    let toks: Vec<&str> = d.split_whitespace().collect();
    let (mut x, mut y) = (0.0f64, 0.0f64);
    let mut out = Vec::new();
    let mut i = 0;
    let num = |i: usize| -> f64 { toks[i].parse().unwrap() };
    while i < toks.len() {
        match toks[i] {
            "M" | "L" => {
                (x, y) = (num(i + 1), num(i + 2));
                out.push(x);
                i += 3;
            }
            "m" | "l" => {
                (x, y) = (x + num(i + 1), y + num(i + 2));
                out.push(x);
                i += 3;
            }
            "H" => {
                x = num(i + 1);
                out.push(x);
                i += 2;
            }
            "h" => {
                x += num(i + 1);
                out.push(x);
                i += 2;
            }
            "V" => {
                y = num(i + 1);
                i += 2;
            }
            "v" => {
                y += num(i + 1);
                i += 2;
            }
            "Q" => {
                out.push(num(i + 1));
                (x, y) = (num(i + 3), num(i + 4));
                out.push(x);
                i += 5;
            }
            "A" => {
                (x, y) = (num(i + 6), num(i + 7));
                out.push(x);
                i += 8;
            }
            "a" => {
                (x, y) = (x + num(i + 6), y + num(i + 7));
                out.push(x);
                i += 8;
            }
            "Z" | "z" => i += 1,
            t => panic!("unknown path command {t} in {d}"),
        }
    }
    let _ = y;
    out
}

/// Every x of every path lies inside the chart: from 0 to its width.
fn assert_inside(svg: &str, what: &str) {
    let w = width(svg);
    for d in paths(svg) {
        for x in xs(&d) {
            assert!(
                (0.0..=w).contains(&x),
                "{what}: x {x} of {d} is outside 0..{w}"
            );
        }
    }
}

fn hidden(bar: u32) -> Option<String> {
    Some(format!(
        r#"{{"row_labels":"hidden","bar_height_px":{bar}}}"#
    ))
}

// 一、最初の日のマイルストーンへ入る辺の矢じり（e5e79bad）: 図の端から入る辺と、棒が阻む辺

#[test]
fn a_head_into_a_milestone_on_the_first_day_stays_inside_a_chart_without_titles() {
    // 6/1 is the first day; b starts on 6/3 and blocks the milestone behind it.
    let tasks = r#"[
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-01","end":"2026-06-01"},
      {"id":"b","title":"B","progress_pct":0,"start":"2026-06-03","end":"2026-06-06"}
    ]"#;
    for deps in [
        r#"[{"blocker_task_id":"x","blocked_task_id":"m","state":"normal","blocker_at":{"edge":"start"}}]"#,
        r#"[{"blocker_task_id":"b","blocked_task_id":"m","state":"normal"}]"#,
    ] {
        for bar in [4, 8, 10, 12, 20] {
            let svg = render_svg(tasks, deps, hidden(bar), None);
            assert_inside(&svg, &format!("bar {bar}, {deps}"));
        }
    }
}

#[test]
fn a_chart_starting_with_its_milestone_on_the_third_keeps_the_head_inside() {
    // The chart whose first day is 6/3, with a milestone on that day.
    let tasks = r#"[
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-03","end":"2026-06-03"},
      {"id":"b","title":"B","progress_pct":0,"start":"2026-06-05","end":"2026-06-08"}
    ]"#;
    for deps in [
        r#"[{"blocker_task_id":"x","blocked_task_id":"m","state":"normal","blocker_at":{"edge":"start"}}]"#,
        r#"[{"blocker_task_id":"b","blocked_task_id":"m","state":"normal"}]"#,
    ] {
        for bar in [4, 8, 10] {
            let svg = render_svg(tasks, deps, hidden(bar), None);
            assert_inside(&svg, &format!("bar {bar}, {deps}"));
        }
    }
}

// 二、最初の日の point の行と棒、最後の日へ右端から入る左向きの矢じり

#[test]
fn heads_into_a_point_row_and_a_bar_on_the_first_day_and_from_the_right_stay_inside() {
    let tasks = r#"[
      {"id":"p","title":"P","progress_pct":0,"start":"2026-06-01","end":"2026-06-01"},
      {"id":"c","title":"C","progress_pct":0,"start":"2026-06-01","end":"2026-06-03"},
      {"id":"z","title":"Z","progress_pct":0,"start":"2026-06-10","end":"2026-06-10"}
    ]"#;
    let rows = r#"[{"kind":"task","task_id":"p","shape":"point"},{"kind":"task","task_id":"c"},
      {"kind":"task","task_id":"z"}]"#;
    let deps = r#"[
      {"blocker_task_id":"x","blocked_task_id":"p","state":"normal","blocker_at":{"edge":"start"}},
      {"blocker_task_id":"y","blocked_task_id":"c","state":"delayed","blocker_at":{"edge":"start"}},
      {"blocker_task_id":"w","blocked_task_id":"z","state":"normal","blocker_at":{"edge":"end"}}
    ]"#;
    for bar in [4, 8, 10, 12] {
        let svg = render_svg(tasks, deps, hidden(bar), Some(rows.to_string()));
        assert_inside(&svg, &format!("bar {bar}"));
    }
}

// 三、余白は棒の高さの半分と 6 の大きい方。題の列がある図と 12 以上の棒は変わらない

#[test]
fn the_margin_widens_only_for_a_low_bar_without_titles() {
    let tasks: Vec<GanttTask> = serde_json::from_str(
        r#"[{"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"}]"#,
    )
    .unwrap();
    let epoch = tasks[0].start;
    let graph = GanttGraph {
        tasks,
        deps: vec![],
    };
    let margin = |row_labels: LabelMode, bar: f64| {
        let options = ChartOptions {
            row_labels,
            bar_height: Some(bar),
            ..ChartOptions::default()
        };
        build_display_list(&graph, epoch, &options)
            .viewport
            .label_width
    };
    for (bar, want) in [
        (4.0, 6.0),
        (8.0, 6.0),
        (10.0, 6.0),
        (12.0, 6.0),
        (20.0, 10.0),
        (30.0, 15.0),
    ] {
        assert_eq!(margin(LabelMode::Hidden, bar), want, "bar {bar}");
    }
    for bar in [4.0, 20.0] {
        assert_eq!(
            margin(LabelMode::Shown, bar),
            120.0,
            "bar {bar} with titles"
        );
    }
}
