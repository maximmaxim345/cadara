//! A sheet drawn without a graphics card, as the Projects page shows it.

use drawing_module::{Drawing, Paper, Scale};
use drawing_workspace::lines::Picture;
use drawing_workspace::sheet_view::{whole_sheet, whole_sheet_primitive, PlacedView, Sheet, Shown};
use drawing_workspace::DrawingWorkspace;
use iced::futures::executor::block_on;
use iced::wgpu;
use iced::widget::shader;
use model_io::sheet::Frame;
use std::sync::Arc;
use view_lines::{Curve2, Item, LineKind, Source, ViewLine};
use workspace_kit::kinds::Kind;

const WIDTH: u32 = 128;
const HEIGHT: u32 = 80;

/// A level A4 sheet with `hidden` or visible lines around a rectangle of 100 x 60 mm at its middle.
fn sheet(hidden: bool) -> Sheet {
    let corners = [[-50.0, -30.0], [50.0, -30.0], [50.0, 30.0], [-50.0, 30.0]];
    let line = |i: usize, hidden| ViewLine {
        curve: Curve2::Line([corners[i], corners[(i + 1) % 4]]),
        kind: LineKind::Edge,
        hidden,
        from: Source {
            solid: 0,
            item: Item::Edge(0),
        },
    };
    let lines: Vec<_> = (0..4).map(|i| line(i, hidden)).collect();
    let picture = Picture::of(&lines, 1.0, true, false);
    let mut empty = drawing_module::Sheet::new("Sheet 1", Paper::A4, Scale::FULL);
    empty.landscape = true;
    let frame = Frame::of(&Drawing::default(), &empty, "Bracket drawing").page();
    Sheet {
        size: empty.size(),
        frame: Shown(Some(Arc::new(Picture::around(&frame)))),
        views: vec![PlacedView {
            id: uuid::Uuid::from_u128(1),
            at: [148.5, 105.0],
            size: picture.size,
            rail: None,
            picture: Shown(Some(Arc::new(picture))),
            label: None,
            dimensions: Vec::new(),
            cuts: Vec::new(),
            balloons: Vec::new(),
            misfit: None,
            gone: false,
            failed: false,
        }],
        ..Sheet::default()
    }
}

fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * WIDTH + x) * 4) as usize;
    pixels[at..at + 4].try_into().expect("four channels")
}

/// The darkest red on row `y` from `from` up to `to`.
fn darkest(pixels: &[u8], y: u32, [from, to]: [u32; 2]) -> u8 {
    let row = (from..to).map(|x| pixel(pixels, x, y)[0]);
    row.min().expect("a few pixels")
}

#[test]
fn a_thumbnail_shows_the_paper_with_its_border_and_the_lines_of_its_views() {
    let pixels = whole_sheet(sheet(false), WIDTH, HEIGHT);
    assert_eq!(pixels.len(), (WIDTH * HEIGHT * 4) as usize);
    // The paper is 78 px high and 110 wide, a millimeter 0.371 px.
    assert_eq!(pixel(&pixels, 3, 40), [0; 4], "beside the paper");
    assert_eq!(pixel(&pixels, 64, 40), [255; 4], "inside the rectangle");
    assert_eq!(pixel(&pixels, 30, 20), [255; 4], "beside the rectangle");
    let middle = HEIGHT / 2;
    // 20 mm in on the left and 10 mm on the right.
    assert!(darkest(&pixels, middle, [14, 19]) < 140, "the left border");
    assert!(darkest(&pixels, middle, [113, 118]) < 140, "the right one");
    assert!(darkest(&pixels, middle, [43, 48]) < 140, "the left side");
    assert!(darkest(&pixels, middle, [80, 85]) < 140, "the right side");
    // The title block is 22 mm high above the border, 10 mm from the edge.
    let above = darkest(&pixels, 66, [90, 110]).min(darkest(&pixels, 67, [90, 110]));
    assert!(above < 200, "the top of the title block: {above}");
}

#[test]
fn hidden_lines_are_lighter_in_a_thumbnail() {
    let pictures = [false, true].map(|hidden| whole_sheet(sheet(hidden), WIDTH, HEIGHT));
    // The middle of a view is that of its visible lines, without any it lies at zero.
    let [visible, hidden] = pictures.map(|pixels| darkest(&pixels, HEIGHT / 2, [43, 48]));
    assert!(visible < hidden && hidden < 250, "{visible} {hidden}");
}

#[test]
fn a_tab_and_a_search_result_are_too_narrow_for_a_sheet() {
    let drawing = Kind::of_workspace::<DrawingWorkspace>();
    assert!(!drawing.thumbnail_reads_at(26.0));
    assert!(!drawing.thumbnail_reads_at(40.0));
    assert!(drawing.thumbnail_reads_at(56.0));
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DESK: f64 = 0.5;

/// The pixels a graphics card draws of `sheet` on a gray desk, `None` where there is none.
fn on_graphics_card(sheet: Sheet, width: u32, height: u32) -> Option<Vec<u8>> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        flags: wgpu::InstanceFlags::empty(),
        ..Default::default()
    });
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()));
    let Ok(adapter) = adapter else {
        eprintln!("Skipped: no headless graphics adapter is available.");
        return None;
    };
    let device = adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    });
    let (device, queue) = block_on(device).expect("an adapter has a device");

    let size = iced::Size::new(width, height);
    let bounds = iced::Rectangle::with_size(size);
    let mut storage = shader::Storage::default();
    let primitive = whole_sheet_primitive(sheet, width, height);
    let viewport = shader::Viewport::with_physical_size(size, 1.0);
    primitive.prepare(
        &device,
        &queue,
        FORMAT,
        &mut storage,
        &bounds.into(),
        &viewport,
    );
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: DESK,
                    g: DESK,
                    b: DESK,
                    a: 1.0,
                }),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    }));
    primitive.render(&mut encoder, &storage, &view, &bounds);
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(width * height * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &output,
            layout: wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(width * 4),
                ..Default::default()
            },
        },
        target.size(),
    );
    queue.submit([encoder.finish()]);
    let slice = output.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| result.expect("it is mapped"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("it draws");
    let pixels = slice.get_mapped_range().to_vec();
    Some(pixels)
}

/// Lines at every angle, round ones and dashed ones, a smooth edge and a frame around the view.
fn varied() -> Sheet {
    let line = |curve, kind, hidden| ViewLine {
        curve,
        kind,
        hidden,
        from: Source {
            solid: 0,
            item: Item::Edge(0),
        },
    };
    let fan = (0..12).map(|step| {
        let (sin, cos) = (f64::from(step) * 0.27).sin_cos();
        let kind = if step == 5 {
            LineKind::Smooth
        } else {
            LineKind::Edge
        };
        let ends = [[10.0 * cos, 10.0 * sin], [70.0 * cos, 55.0 * sin]];
        line(Curve2::Line(ends), kind, step % 4 == 1)
    });
    let ring = |radius: f64, hidden| {
        let points = (0..=60).map(|step| {
            let (sin, cos) = (f64::from(step) * std::f64::consts::TAU / 60.0).sin_cos();
            [radius * cos, radius * sin - 20.0]
        });
        line(Curve2::Polyline(points.collect()), LineKind::Edge, hidden)
    };
    let lines: Vec<_> = fan.chain([ring(30.0, false), ring(18.0, true)]).collect();
    let picture = Picture::of(&lines, 1.0, true, false);
    let mut sheet = sheet(false);
    sheet.views[0].size = picture.size;
    sheet.views[0].picture = Shown(Some(Arc::new(picture)));
    sheet.views[0].failed = true;
    sheet
}

#[test]
fn a_graphics_card_draws_the_same_sheet() {
    // Both widths make rows of a multiple of 256 bytes, which copying from a graphics card needs.
    for (width, height) in [(WIDTH, HEIGHT), (512, 320)] {
        let Some(card) = on_graphics_card(varied(), width, height) else {
            return;
        };
        let own = whole_sheet(varied(), width, height);
        let on_desk = own.as_chunks::<4>().0.iter().flat_map(|pixel| {
            let covered = f64::from(pixel[3]) / 255.0;
            let over = |color: u8| f64::from(color) * covered + DESK * 255.0 * (1.0 - covered);
            [over(pixel[0]), over(pixel[1]), over(pixel[2])]
        });
        let card = card
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]]);
        let off = (card.map(f64::from).zip(on_desk))
            .map(|(card, own)| (card - own).abs())
            .fold(0.0, f64::max);
        eprintln!("{width} x {height}: at most {off:.1} of 255 apart");
        assert!(off <= 4.0, "{off} apart at {width} x {height}");
    }
}
