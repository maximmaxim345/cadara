#![cfg(debug_driver)]

use std::time::Duration;
use viewport::frame_timing::{Frame, Measurement, Summary, Target};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn target(width: u32, height: u32) -> Target {
    Target {
        window: [width, height],
        scale_factor: 2.0,
        bounds: iced::Rectangle::new(
            iced::Point::ORIGIN,
            iced::Size::new(width as f32 / 2.0, height as f32 / 2.0),
        ),
    }
}

#[test]
fn summary_takes_the_nearest_rank() {
    let times: Vec<Duration> = (1..=10).rev().map(ms).collect();
    assert_eq!(
        Summary::of(&times),
        Some(Summary {
            count: 10,
            median: ms(5),
            p90: ms(9),
            max: ms(10),
        })
    );
    let one = Summary::of(&[ms(3)]).expect("one time");
    assert_eq!((one.median, one.p90, one.max), (ms(3), ms(3), ms(3)));
    assert_eq!(Summary::of(&[]), None);
}

#[test]
fn report_keeps_its_format() {
    let frame = |interval: Option<u64>, scene, prepare, render, renderer, triangles| Frame {
        interval: interval.map(Duration::from_micros),
        scene: Duration::from_micros(scene),
        prepare: Duration::from_micros(prepare),
        render: Duration::from_micros(render),
        renderer: Some(renderer),
        triangles: Some(triangles),
        target: Some(target(2800, 1800)),
        view: Some("Plate (Part)".into()),
    };
    let measurement = Measurement {
        frames: vec![
            frame(None, 100, 200, 50, "rasterizer", 1200),
            frame(Some(16_700), 0, 250, 40, "rasterizer", 1200),
            frame(Some(16_600), 0, 900, 60, "ray tracer (Metal)", 1250),
        ],
        updates: vec![Duration::from_micros(30), Duration::from_micros(10)],
        notes: vec![("ray_done", vec![Duration::from_micros(2500)])],
        duration: Duration::from_millis(1500),
    };
    let report = measurement.report(&[("build", "0.1.0 (abc, 2026-12-18) release".into())]);
    assert_eq!(
        report,
        "# CADara frame timing
build: 0.1.0 (abc, 2026-12-18) release
document: Plate (Part)
measured: 3 frames, 2 events in 1.500 s
window: 2800x1800 physical, scale factor 2, viewport 1400x900 logical
renderer: rasterizer (2 frames), ray tracer (Metal) (1 frame)
triangles: 1200 to 1250

ms           count     median        p90        max
update           2      0.010      0.030      0.030
scene            3      0.000      0.100      0.100
prepare          3      0.250      0.900      0.900
render           3      0.050      0.060      0.060
cpu              3      0.350      0.960      0.960
interval         2     16.600     16.700     16.700
ray_done         1      2.500      2.500      2.500

raw update: 0.030 0.010
raw scene: 0.100 0.000 0.000
raw prepare: 0.200 0.250 0.900
raw render: 0.050 0.040 0.060
raw cpu: 0.350 0.290 0.960
raw interval: 16.700 16.600
raw ray_done: 2.500
"
    );
}

#[test]
fn report_counts_the_frames_of_each_window_and_document() {
    let frame = |width, height, view: &str| Frame {
        target: Some(target(width, height)),
        view: Some(view.into()),
        ..Frame::default()
    };
    let measurement = Measurement {
        frames: vec![
            frame(2800, 1800, "Plate (Part)"),
            frame(2800, 1800, "Plate (Part)"),
            frame(2000, 1400, "Plate (Part)"),
            frame(2000, 1400, "Joints (Assembly)"),
        ],
        ..Measurement::default()
    };
    let report = measurement.report(&[]);
    let line = |key: &str| {
        report
            .lines()
            .find(|l| l.starts_with(key))
            .unwrap_or_else(|| panic!("the report has a {key} line"))
            .to_owned()
    };
    assert_eq!(
        line("document:"),
        "document: changed, Plate (Part) (3 frames), Joints (Assembly) (1 frame)"
    );
    assert_eq!(
        line("window:"),
        "window: changed, 2800x1800 physical, scale factor 2, viewport 1400x900 logical (2 frames), \
         2000x1400 physical, scale factor 2, viewport 1000x700 logical (2 frames)"
    );
    let none = Measurement::default().report(&[]);
    assert!(none.contains("document: no frame drawn\nmeasured: 0 frames"));
    assert!(none.contains("window: no frame drawn\nrenderer: none\n"));
}
