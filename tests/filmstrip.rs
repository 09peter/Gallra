//! Runs the filmstrip column without a window through `Context::run_ui`.

use eframe::egui::{
    Color32, Context, Event, FontId, FullOutput, Modifiers, MouseWheelSource, MouseWheelUnit,
    PointerButton, Pos2, RawInput, Rect, Shape, TextureId, TouchPhase, ViewportId, vec2,
};
use gallra::cull::{Culler, Photo};
use gallra::filmstrip::Filmstrip;
use gallra::loader::Slot;
use gallra::theme;
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// The texture every thumbnail uses in these tests, so its drawing can be found.
const THUMB_TEXTURE: TextureId = TextureId::User(7);

fn culler(stars: &[u8]) -> Culler {
    let photos = stars
        .iter()
        .enumerate()
        .map(|(i, &stars)| Photo {
            path: PathBuf::from(format!("DSC_{i:04}.NEF")),
            stars,
        })
        .collect();
    Culler::new(photos)
}

fn input(events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 800.0))),
        events,
        ..Default::default()
    }
}

fn click(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// What one frame of the column produced.
struct Frame {
    action: Option<usize>,
    /// Paths of the thumbnails asked for, in drawing order.
    asked: Vec<PathBuf>,
    output: FullOutput,
}

/// Runs one frame of the column, in a window of the usual size.
fn frame(ctx: &Context, filmstrip: &mut Filmstrip, culler: &Culler, events: Vec<Event>) -> Frame {
    frame_in(ctx, filmstrip, culler, events, 800.0)
}

/// Runs one frame of the column in a window `height` points tall. Each frame is 1/60 s later
/// than the one before, as in the app.
fn frame_in(
    ctx: &Context,
    filmstrip: &mut Filmstrip,
    culler: &Culler,
    events: Vec<Event>,
    height: f32,
) -> Frame {
    let asked = RefCell::new(Vec::new());
    let mut action = None;
    let mut raw = input(events);
    raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, height)));
    raw.time = Some(ctx.input(|i| i.time) + 1.0 / 60.0);
    let mut output = ctx.run_ui(raw, |ui| {
        action = filmstrip.show(ui, culler, |path: &Path| {
            asked.borrow_mut().push(path.to_path_buf());
            Slot::Ready(THUMB_TEXTURE)
        });
    });
    output.textures_delta.clear();
    Frame {
        action,
        asked: asked.into_inner(),
        output,
    }
}

/// The drawn thumbnails in drawing order: box, clip rectangle (the scroll area) and tint.
fn thumbs(output: &FullOutput) -> Vec<(Rect, Rect, Color32)> {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Mesh(mesh) if mesh.texture_id == THUMB_TEXTURE => {
                Some((mesh.calc_bounds(), shape.clip_rect, mesh.vertices[0].color))
            }
            _ => None,
        })
        .collect()
}

/// All text drawn in the frame, one string per text shape.
fn texts(output: &FullOutput) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        })
        .collect()
}

/// The position of a thumbnail from its path, such as `DSC_0003.NEF` for 3.
fn index_of(path: &Path) -> usize {
    path.to_string_lossy()[4..8].parse().unwrap()
}

#[test]
fn star_and_ellipsis_render_with_default_fonts() {
    let ctx = Context::default();
    let mut output = ctx.run_ui(input(vec![]), |_| {});
    output.textures_delta.clear();
    let has = ctx.fonts_mut(|fonts| fonts.has_glyph(&FontId::proportional(13.0), '★'));
    assert!(has, "the proportional font has no ★");
    let ellipsis = ctx.fonts_mut(|fonts| fonts.has_glyph(&FontId::proportional(13.0), '…'));
    assert!(ellipsis, "the proportional font has no …");
}

#[test]
fn failed_thumbnail_says_cant_read_centred_in_its_box() {
    let ctx = Context::default();
    let culler = culler(&[0, 0]);
    let mut output = ctx.run_ui(input(vec![]), |ui| {
        Filmstrip::default().show(ui, &culler, |_: &Path| Slot::Failed("damaged".into()));
    });
    output.textures_delta.clear();
    let text = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Can't read" => Some(t.clone()),
            _ => None,
        })
        .expect("no \"Can't read\" drawn");
    assert_eq!(text.fallback_color, theme::SECONDARY);
    let centre = text.visual_bounding_rect().center();
    let boxed = output.shapes.iter().any(|s| match &s.shape {
        // The text is whole pixels, so its centre can be half a point off the box's centre.
        Shape::Rect(r) => r.fill == theme::HOVER && r.rect.center().distance(centre) < 1.0,
        _ => false,
    });
    assert!(boxed, "\"Can't read\" is not centred in a thumbnail box");
}

#[test]
fn only_visible_thumbnails_are_asked_for() {
    let ctx = Context::default();
    let stars = vec![0u8; 10_000];
    let frame = frame(&ctx, &mut Filmstrip::default(), &culler(&stars), vec![]);
    assert!(!frame.asked.is_empty());
    assert!(
        frame.asked.len() < 50,
        "asked for {} thumbnails",
        frame.asked.len()
    );
}

#[test]
fn clicking_a_thumbnail_selects_it() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let culler = culler(&[0; 20]);
    let laid_out = frame(&ctx, &mut filmstrip, &culler, vec![]);
    let (rect, _, _) = thumbs(&laid_out.output)[3];
    let at = rect.center();
    frame(&ctx, &mut filmstrip, &culler, vec![Event::PointerMoved(at)]);
    frame(&ctx, &mut filmstrip, &culler, vec![click(at, true)]);
    let released = frame(&ctx, &mut filmstrip, &culler, vec![click(at, false)]);
    let expected = index_of(&laid_out.asked[3]);
    assert_eq!(released.action, Some(expected));
}

#[test]
fn selection_change_centres_the_photo() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let mut culler = culler(&[0; 200]);
    frame(&ctx, &mut filmstrip, &culler, vec![]);
    culler.go_to(100);
    let moved = frame(&ctx, &mut filmstrip, &culler, vec![]);
    let (frame_rect, clip) = selected(&moved.output);
    let offset = (frame_rect.center().y - clip.center().y).abs();
    assert!(
        offset <= 53.0,
        "selected frame is {offset} points from the middle"
    );
}

#[test]
fn long_name_is_cut_in_the_middle_and_its_number_kept() {
    let ctx = Context::default();
    let long = format!("{}0420.NEF", "DSC_".repeat(20));
    let culler = Culler::new(vec![Photo {
        path: PathBuf::from(long),
        stars: 3,
    }]);
    let frame = frame(&ctx, &mut Filmstrip::default(), &culler, vec![]);
    let name = texts(&frame.output)
        .into_iter()
        .find(|text| text.contains('…'))
        .expect("no cut name drawn");
    assert!(name.ends_with("0420"), "name was {name:?}");
}

/// The selected thumbnail's box and the scroll area's clip rectangle, in the frame drawn.
fn selected(output: &FullOutput) -> (Rect, Rect) {
    let mounts: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) if r.fill == theme::MOUNT => Some((r.rect, s.clip_rect)),
            _ => None,
        })
        .collect();
    assert_eq!(mounts.len(), 1, "exactly one frame is selected");
    mounts[0]
}

/// Row pitch and thumbnail height, as the column draws them.
const ROW: f32 = 139.0;
const FRAME_H: f32 = 134.0;

/// Asserts that the selected thumbnail of `n` photos is drawn where the strip puts it: in the
/// middle, or as near as the first and last photo allow, with the scroll offset kept in range.
fn assert_placed(output: &FullOutput, pos: usize, n: usize, what: &str) {
    let (frame, clip) = selected(output);
    let view = clip.height();
    let range = (n as f32 * ROW - view).max(0.0);
    let offset = (pos as f32 * ROW + FRAME_H / 2.0 - view / 2.0).clamp(0.0, range);
    let want = pos as f32 * ROW + FRAME_H / 2.0 - offset;
    let got = frame.center().y - clip.min.y;
    assert!(
        (got - want).abs() <= 1.0,
        "{what}: selected photo {pos} of {n} is drawn {got} points down, want {want}"
    );
}

/// A culler of photos named by their positions in the folder: `DSC_0040.NEF` is 40.
fn culler_of(numbers: &[usize]) -> Culler {
    Culler::new(
        numbers
            .iter()
            .map(|i| Photo {
                path: PathBuf::from(format!("DSC_{i:04}.NEF")),
                stars: 0,
            })
            .collect(),
    )
}

#[test]
fn holding_right_keeps_the_selection_placed_in_every_frame() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let mut culler = culler(&[0; 200]);
    frame(&ctx, &mut filmstrip, &culler, vec![]);
    for position in 0..200 {
        culler.go_to(position);
        let moved = frame(&ctx, &mut filmstrip, &culler, vec![]);
        assert_placed(&moved.output, position, 200, "holding right");
    }
}

#[test]
fn last_photo_sits_on_the_bottom_with_no_gap_in_every_frame() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let mut culler = culler(&[0; 200]);
    frame(&ctx, &mut filmstrip, &culler, vec![]);
    culler.go_to(199);
    let mut last = None;
    for n in 0..30 {
        let drawn = frame(&ctx, &mut filmstrip, &culler, vec![]);
        let (rect, clip) = selected(&drawn.output);
        assert!(
            (rect.bottom() + 4.0 - clip.bottom()).abs() <= 1.0,
            "frame {n}: last photo bottom {} is not at the strip's bottom {}",
            rect.bottom(),
            clip.bottom()
        );
        if let Some(previous) = last {
            assert_eq!(rect, previous, "frame {n}: the strip moved");
        }
        last = Some(rect);
    }
}

#[test]
fn a_folder_that_opens_on_a_late_photo_is_placed_from_the_second_frame() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let mut culler = culler(&[0; 200]);
    culler.go_to(150);
    frame(&ctx, &mut filmstrip, &culler, vec![]);
    for n in 0..30 {
        let drawn = frame(&ctx, &mut filmstrip, &culler, vec![]);
        assert_placed(
            &drawn.output,
            150,
            200,
            &format!("frame {n} after the open"),
        );
    }
}

#[test]
fn a_filter_that_moves_the_same_photo_is_placed_within_two_frames() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let folder: Vec<usize> = (0..60).collect();
    let mut long = culler_of(&folder);
    long.go_to(40);
    frame(&ctx, &mut filmstrip, &long, vec![]);
    frame(&ctx, &mut filmstrip, &long, vec![]);
    // The same photo, now third in a list of the same length: the strip must not keep its place.
    let mut moved: Vec<usize> = (0..60).filter(|&i| i != 40).collect();
    moved.insert(2, 40);
    let mut moved = culler_of(&moved);
    moved.go_to(2);
    frame(&ctx, &mut filmstrip, &moved, vec![]);
    for n in 0..30 {
        let drawn = frame(&ctx, &mut filmstrip, &moved, vec![]);
        assert_placed(&drawn.output, 2, 60, &format!("frame {n} after the move"));
    }
}

#[test]
fn a_list_that_shrinks_to_a_short_one_is_placed_within_two_frames() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let mut long = culler_of(&(0..60).collect::<Vec<_>>());
    long.go_to(40);
    frame(&ctx, &mut filmstrip, &long, vec![]);
    frame(&ctx, &mut filmstrip, &long, vec![]);
    let short = culler_of(&[40, 41, 42]);
    frame(&ctx, &mut filmstrip, &short, vec![]);
    for n in 0..30 {
        let drawn = frame(&ctx, &mut filmstrip, &short, vec![]);
        assert_placed(&drawn.output, 0, 3, &format!("short list, frame {n}"));
    }
}

#[test]
fn a_longer_list_with_a_late_selection_is_placed_within_two_frames() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    frame(&ctx, &mut filmstrip, &culler_of(&[0, 1, 2]), vec![]);
    let mut long = culler_of(&(0..60).collect::<Vec<_>>());
    long.go_to(59);
    frame(&ctx, &mut filmstrip, &long, vec![]);
    frame(&ctx, &mut filmstrip, &long, vec![]);
    for n in 0..30 {
        let drawn = frame(&ctx, &mut filmstrip, &long, vec![]);
        assert_placed(&drawn.output, 59, 60, &format!("frame {n} after"));
    }
}

#[test]
fn resizing_the_view_keeps_the_selected_photo_whole_and_in_view() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let mut culler = culler(&[0; 200]);
    culler.go_to(199);
    frame_in(&ctx, &mut filmstrip, &culler, vec![], 800.0);
    frame_in(&ctx, &mut filmstrip, &culler, vec![], 800.0);
    for (n, height) in [774.0, 774.0, 800.0, 800.0, 700.0, 700.0]
        .into_iter()
        .enumerate()
    {
        let drawn = frame_in(&ctx, &mut filmstrip, &culler, vec![], height);
        let (rect, clip) = selected(&drawn.output);
        assert!(
            rect.top() >= clip.top() - 0.5 && rect.bottom() <= clip.bottom() + 0.5,
            "resize {n} ({height}): selected {rect:?} is not inside the strip {clip:?}"
        );
    }
}

#[test]
fn hand_scrolling_is_not_undone_while_the_selection_stays() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let mut culler = culler(&[0; 200]);
    culler.go_to(100);
    frame(&ctx, &mut filmstrip, &culler, vec![]);
    frame(&ctx, &mut filmstrip, &culler, vec![]);
    let at = Pos2::new(84.0, 400.0);
    frame(&ctx, &mut filmstrip, &culler, vec![Event::PointerMoved(at)]);
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -400.0),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
        source: MouseWheelSource::Wheel,
    };
    frame(&ctx, &mut filmstrip, &culler, vec![wheel]);
    // The pointer leaves, so that no thumbnail is tinted by hover.
    frame(&ctx, &mut filmstrip, &culler, vec![Event::PointerGone]);
    let scrolled = selected(&frame(&ctx, &mut filmstrip, &culler, vec![]).output).0;
    for n in 0..30 {
        let drawn = frame(&ctx, &mut filmstrip, &culler, vec![]);
        assert_eq!(
            selected(&drawn.output).0,
            scrolled,
            "frame {n}: the strip went back"
        );
    }
}

#[test]
fn at_rest_the_strip_asks_for_no_frames() {
    let ctx = Context::default();
    let mut filmstrip = Filmstrip::default();
    let mut culler = culler(&[0; 200]);
    culler.go_to(100);
    let idle = std::time::Duration::MAX;
    // The scroll bar fades out for a while after the strip moves; the strip is at rest once it has.
    let mut settled = false;
    for _ in 0..600 {
        let drawn = frame(&ctx, &mut filmstrip, &culler, vec![]);
        if drawn.output.viewport_output[&ViewportId::ROOT].repaint_delay == idle {
            settled = true;
            break;
        }
    }
    assert!(settled, "the strip kept asking for frames");
}
