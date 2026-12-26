//! A picture to look at: fit in its room or at a size of its own (the
//! buttons, the wheel around the pointer, dragged about), on a background to see it against. An SVG's
//! preview and an image file's tab show theirs so.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, button::{Button, ButtonGroup, ButtonVariants as _}, h_flex, scroll::Scrollbar, v_flex};
use gpui_kit::{prelude::FluentBuilder as _, *};

actions!(ideae_picture, [PictureZoomIn, PictureZoomOut, PictureActualSize, PictureFit]);

/// The key context of a picture with the keyboard: its zoom keys over the
/// same keys elsewhere (an editor's fold, the text's size).
pub const KEY_CONTEXT: &str = "Picture";

/// What is behind the picture: what is clear in it shows this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Back {
    /// The theme's background, as the picture would be in the app.
    #[default]
    Theme,
    Checker,
    Light,
    Dark,
}

impl Back {
    const ALL: [Back; 4] = [Back::Theme, Back::Checker, Back::Light, Back::Dark];
}

/// The last background chosen: a picture opened next starts on it.
static LAST_BACK: AtomicU8 = AtomicU8::new(0);

const LEAST_ZOOM: f32 = 0.05;
const MOST_ZOOM: f32 = 32.;

/// Kept clear around the picture.
const AROUND: Pixels = px(16.);

/// The scale at which all of a picture is in its room, no larger than `most`.
fn fit_scale(room: Size<Pixels>, around: Pixels, own: Size<Pixels>, most: Option<Size<Pixels>>) -> f32 {
    let within = |space: Size<Pixels>| (space.width / own.width.max(px(1.))).min(space.height / own.height.max(px(1.)));
    let inner = size((room.width - around * 2.).max(px(1.)), (room.height - around * 2.).max(px(1.)));
    within(inner).min(within(most.unwrap_or(own)))
}

/// `picture`, whose own size is `own`, in the middle of its room and all of
/// it seen. Its size is told outright once the room is known, in the same
/// frame: by percentages a picture takes its proportions from its width
/// alone, and a tall one runs out below the room.
pub fn fitted(picture: impl Styled + IntoElement + 'static, around: Pixels, own: Size<Pixels>, most: Option<Size<Pixels>>) -> impl IntoElement {
    canvas(
        move |room, window, cx| {
            let scale = fit_scale(room.size, around, own, most);
            let mut fitted = div().size_full().flex().items_center().justify_center().child(picture.flex_none().w(own.width * scale).h(own.height * scale)).into_any_element();
            fitted.prepaint_as_root(room.origin, room.size.map(AvailableSpace::Definite), window, cx);
            fitted
        },
        |_, mut fitted, window, cx| fitted.paint(window, cx),
    )
    .size_full()
}

/// The scroll along one side that keeps what is at `at` of the room there
/// when the picture goes from one length to another: centered while it is
/// shorter than the room, `AROUND` before it once it is longer.
fn kept_under(at: Pixels, offset: Pixels, room: Pixels, before: Pixels, after: Pixels) -> Pixels {
    let start = |length: Pixels| ((room - length) / 2.).max(AROUND);
    let share = (at - offset - start(before)) / before.max(px(0.01));
    let least = (room - after - AROUND * 2.).min(px(0.));
    (at - after * share - start(after)).clamp(least, px(0.))
}

pub struct PictureView {
    image: Option<ImageSource>,
    /// What was shown last, as its owner tells it: the same one is not shown again.
    key: u64,
    /// Its own size, at 100 %.
    size: Option<Size<Pixels>>,
    /// Fit, it grows no larger than this.
    most: Option<Size<Pixels>>,
    caption: SharedString,
    /// None: fit in the room.
    zoom: Option<f32>,
    back: Back,
    /// The room it was last drawn in, its bar not in it.
    room: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    scroll: ScrollHandle,
    /// Held to be dragged: where the pointer took it, and its scroll then.
    held: Option<(Point<Pixels>, Point<Pixels>)>,
    focus: FocusHandle,
}

impl PictureView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.on_release(|this: &mut Self, cx| {
            if let Some(image) = &this.image {
                release(image, cx);
            }
        })
        .detach();
        let back = Back::ALL.get(LAST_BACK.load(Ordering::Relaxed) as usize).copied().unwrap_or_default();
        PictureView { image: None, key: 0, size: None, most: None, caption: SharedString::default(), zoom: None, back, room: Default::default(), scroll: ScrollHandle::new(), held: None, focus: cx.focus_handle() }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// A picture by its owner's `key`, its size at 100 %, the most it grows to fit, a word on it.
    pub fn show(&mut self, key: u64, image: ImageSource, size: Option<Size<Pixels>>, most: Option<Size<Pixels>>, caption: SharedString, cx: &mut Context<Self>) {
        if self.image.is_some() && self.key == key && self.size == size && self.caption == caption {
            return;
        }
        if let Some(old) = self.image.as_ref().filter(|old| !same(old, &image)) {
            release(old, cx);
        }
        (self.key, self.image, self.size, self.most, self.caption) = (key, Some(image), size, most, caption);
        cx.notify();
    }

    fn zoom_to(&mut self, zoom: Option<f32>, cx: &mut Context<Self>) {
        // A picture so large that it fits at less can be made as small as that.
        let least = self.size.map_or(LEAST_ZOOM, |own| fit_scale(self.room.get().size, AROUND, own, self.most).min(LEAST_ZOOM));
        self.zoom = zoom.map(|z| z.clamp(least, MOST_ZOOM));
        if self.zoom.is_none() {
            self.held = None;
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        cx.notify();
    }

    /// The scale it is shown at.
    fn scale(&self) -> f32 {
        self.zoom.or_else(|| Some(fit_scale(self.room.get().size, AROUND, self.size?, self.most))).unwrap_or(1.)
    }

    /// By steps of a tenth, from fit too: the point of the picture under `pointer` stays under it.
    fn zoom_at(&mut self, steps: f32, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        self.zoom_around(self.scale() * 1.1f32.powf(steps), pointer, cx);
    }

    fn zoom_around(&mut self, zoom: f32, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let (room, before) = (self.room.get(), self.scale());
        let offset = if self.zoom.is_some() { self.scroll.offset() } else { Point::default() };
        self.zoom_to(Some(zoom), cx);
        let Some(own) = self.size else { return };
        let (after, at) = (self.scale(), pointer - room.origin);
        self.scroll.set_offset(point(
            kept_under(at.x, offset.x, room.size.width, own.width * before, own.width * after),
            kept_under(at.y, offset.y, room.size.height, own.height * before, own.height * after),
        ));
        // Zoomed while held: dragged on from where it is now.
        let moved = self.scroll.offset() - offset;
        if let Some((_, from)) = &mut self.held {
            *from = *from + moved;
        }
    }

    /// By a button or a key: around the middle of the room.
    fn zoom_by(&mut self, steps: f32, cx: &mut Context<Self>) {
        self.zoom_at(steps, self.room.get().center(), cx);
    }

    /// Scrolled there, or as near as it goes.
    fn move_to(&mut self, offset: Point<Pixels>, cx: &mut Context<Self>) {
        let most = self.scroll.max_offset();
        self.scroll.set_offset(point(offset.x.clamp(-most.x, px(0.)), offset.y.clamp(-most.y, px(0.))));
        cx.notify();
    }

    /// Whether it is larger than its room: there is somewhere to drag it.
    fn movable(&self) -> bool {
        let most = self.scroll.max_offset();
        self.zoom.is_some() && (most.x > px(0.) || most.y > px(0.))
    }

    fn set_back(&mut self, back: Back, cx: &mut Context<Self>) {
        self.back = back;
        LAST_BACK.store(Back::ALL.iter().position(|b| *b == back).unwrap_or(0) as u8, Ordering::Relaxed);
        cx.notify();
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = match self.zoom {
            Some(z) => format!("{:.0} %", z * 100.),
            // Its scale there, known once it has been drawn.
            None if self.size.is_some() && self.room.get().size.width > px(0.) => format!("{:.0} %", self.scale() * 100.),
            None => "Fit".into(),
        };
        let backs = [(Back::Theme, "Theme", "The theme's background"), (Back::Checker, "▦", "A checkerboard: what is clear shows"), (Back::Light, "Light", "White behind it"), (Back::Dark, "Dark", "Black behind it")];
        let back = self.back;
        h_flex()
            .w_full()
            .gap_2()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .border_t_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().min_w_0().truncate().child(self.caption.clone()))
            .child(
                h_flex()
                    .gap_1()
                    .child(Button::new("picture-fit").xsmall().ghost().label("Fit").selected(self.zoom.is_none()).tooltip(format!("Fit in the room ({})", crate::keymap::label("picture_fit"))).on_click(crate::learn::clicked("picture_fit", cx.listener(|this, _, _, cx| this.zoom_to(None, cx)))))
                    .child(Button::new("picture-actual").xsmall().ghost().label("1:1").selected(self.zoom == Some(1.)).tooltip(format!("Its own size ({})", crate::keymap::label("picture_actual_size"))).on_click(crate::learn::clicked("picture_actual_size", cx.listener(|this, _, _, cx| this.zoom_to(Some(1.), cx)))))
                    .child(Button::new("picture-smaller").xsmall().ghost().label("−").tooltip(format!("Smaller ({}, the wheel)", crate::keymap::label("picture_zoom_out"))).on_click(crate::learn::clicked("picture_zoom_out", cx.listener(|this, _, _, cx| this.zoom_by(-3., cx)))))
                    .child(div().id("picture-zoom").test_support().min_w(px(40.)).text_center().child(zoom))
                    .child(Button::new("picture-larger").xsmall().ghost().label("+").tooltip(format!("Larger ({}, the wheel)", crate::keymap::label("picture_zoom_in"))).on_click(crate::learn::clicked("picture_zoom_in", cx.listener(|this, _, _, cx| this.zoom_by(3., cx))))),
            )
            .child(
                ButtonGroup::new("picture-back")
                    .xsmall()
                    .ghost()
                    .children(backs.iter().enumerate().map(|(ix, &(each, label, tip))| Button::new(("picture-back", ix)).label(label).tooltip(tip).selected(back == each)))
                    .on_click(cx.listener(move |this, clicked: &Vec<usize>, _, cx| {
                        if let Some(&(each, _, _)) = clicked.first().and_then(|&ix| backs.get(ix)) {
                            this.set_back(each, cx);
                        }
                    })),
            )
    }
}

/// Squares behind a picture, drawn for the part in view.
fn checker(cx: &App) -> impl IntoElement {
    let dark = cx.theme().mode.is_dark();
    let (a, b) = if dark { (hsla(0., 0., 0.22, 1.), hsla(0., 0., 0.3, 1.)) } else { (hsla(0., 0., 1., 1.), hsla(0., 0., 0.86, 1.)) };
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let side = px(8.);
            let shown = bounds.intersect(&window.content_mask().bounds);
            window.paint_quad(fill(bounds, a));
            if shown.size.width <= px(0.) || shown.size.height <= px(0.) {
                return;
            }
            let (from_x, from_y) = (((shown.left() - bounds.left()) / side).floor() as i64, ((shown.top() - bounds.top()) / side).floor() as i64);
            let (to_x, to_y) = (((shown.right() - bounds.left()) / side).ceil() as i64, ((shown.bottom() - bounds.top()) / side).ceil() as i64);
            for y in from_y..to_y {
                for x in from_x..to_x {
                    if (x + y) % 2 == 0 {
                        continue;
                    }
                    let origin = point(bounds.left() + side * x as f32, bounds.top() + side * y as f32);
                    let square = Bounds { origin, size: size(side, side) }.intersect(&bounds);
                    window.paint_quad(fill(square, b));
                }
            }
        },
    )
    .absolute()
    .size_full()
}

/// The wheel zooms around the pointer, with Shift it goes sideways; a
/// touchpad's two fingers move the picture, with Ctrl they zoom. Taken
/// before the scrolling inside, which would move the picture first. A
/// picture held is dragged wherever the pointer goes.
fn hand(view: WeakEntity<PictureView>) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let wheeled = view.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || !hitbox.is_hovered(window) {
                    return;
                }
                // With Shift, or a wheel that tilts.
                let tilted = matches!(event.delta, ScrollDelta::Lines(lines) if lines.y == 0. && lines.x != 0.);
                let sideways = !event.modifiers.control && (event.modifiers.shift || tilted);
                if !sideways && !event.modifiers.control && matches!(event.delta, ScrollDelta::Pixels(_)) {
                    return;
                }
                cx.stop_propagation();
                let _ = wheeled.update(cx, |this, cx| {
                    if sideways {
                        let delta = event.delta.pixel_delta(px(20.));
                        this.move_to(this.scroll.offset() + point(delta.x + delta.y, px(0.)), cx);
                        return;
                    }
                    let steps = crate::zoom::smooth_steps(&event.delta);
                    if steps != 0. {
                        this.zoom_at(steps, event.position, cx);
                    }
                });
            });
            let moved = view.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    let _ = moved.update(cx, |this, cx| {
                        let Some((from, offset)) = this.held else { return };
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.move_to(offset + (event.position - from), cx);
                        } else {
                            this.held = None;
                            cx.notify();
                        }
                    });
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    let _ = view.update(cx, |this, cx| {
                        if this.held.take().is_some() {
                            cx.notify();
                        }
                    });
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl Render for PictureView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(image) = self.image.clone() else { return v_flex().size_full().into_any_element() };
        let behind = |pic: Stateful<Div>, cx: &App| match self.back {
            Back::Theme => pic,
            Back::Checker => pic.child(checker(cx)),
            Back::Light => pic.bg(gpui_kit::white()),
            Back::Dark => pic.bg(gpui_kit::black()),
        };
        let picture = img(image.clone()).absolute().size_full().object_fit(ObjectFit::Contain);
        let area = match (self.zoom, self.size) {
            (Some(zoom), Some(own)) => {
                let shown = size(own.width * zoom, own.height * zoom);
                // Its own size, not the room's: centered in the room, what is larger would stick out to the left and the top, out of reach.
                div().id("picture-scroll").test_support().size_full().flex().items_start().overflow_scroll().track_scroll(&self.scroll).child(
                    div().flex_none().min_w_full().min_h_full().p(AROUND).flex().items_center().justify_center().child(
                        behind(div().id("picture").relative().flex_none().w(shown.width).h(shown.height), cx).test_support().child(picture),
                    ),
                )
            }
            (None, Some(own)) => {
                let pic = behind(div().id("picture").relative(), cx).test_support().child(picture);
                div().id("picture-scroll").test_support().size_full().child(fitted(pic, AROUND, own, self.most))
            }
            // Its size is not read yet, or cannot be.
            (_, None) => {
                let pic = behind(div().id("picture").relative().size_full(), cx).test_support().child(img(image).absolute().size_full().object_fit(ObjectFit::ScaleDown));
                div().id("picture-scroll").test_support().size_full().p(AROUND).child(pic)
            }
        };
        let (focus, room, this) = (self.focus.clone(), self.room.clone(), cx.entity().downgrade());
        v_flex()
            .id("picture-view")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !focus.contains_focused(window, cx) {
                    focus.focus(window, cx);
                }
            })
            .on_action(cx.listener(|this, _: &PictureZoomIn, _, cx| this.zoom_by(3., cx)))
            .on_action(cx.listener(|this, _: &PictureZoomOut, _, cx| this.zoom_by(-3., cx)))
            .on_action(cx.listener(|this, _: &PictureActualSize, _, cx| this.zoom_to(Some(1.), cx)))
            .on_action(cx.listener(|this, _: &PictureFit, _, cx| this.zoom_to(None, cx)))
            .size_full()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .when(self.movable(), |this| this.cursor(if self.held.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand }))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        if event.click_count == 2 {
                            // Its own size around the pointer, and back to all of it.
                            this.held = None;
                            return if this.zoom.is_some() { this.zoom_to(None, cx) } else { this.zoom_around(1., event.position, cx) };
                        }
                        // Not by its scrollbars, along the right and the bottom.
                        let far = this.room.get().bottom_right() - event.position;
                        if this.movable() && far.x > AROUND && far.y > AROUND {
                            this.held = Some((event.position, this.scroll.offset()));
                            cx.notify();
                        }
                    }))
                    .child(canvas(
                        move |bounds, _, cx| {
                            // The scale it fits at, told in the bar, goes with the room.
                            if room.replace(bounds).size != bounds.size {
                                let this = this.clone();
                                cx.defer(move |cx| {
                                    let _ = this.update(cx, |_, cx| cx.notify());
                                });
                            }
                        },
                        |_, _, _, _| (),
                    ).absolute().size_full())
                    .child(area)
                    .when(self.zoom.is_some(), |this| {
                        this.child(div().absolute().inset_0().child(Scrollbar::new(&self.scroll)))
                    })
                    .child(hand(cx.entity().downgrade())),
            )
            .child(self.render_bar(cx))
            .into_any_element()
    }
}

fn same(a: &ImageSource, b: &ImageSource) -> bool {
    match (a, b) {
        (ImageSource::Resource(a), ImageSource::Resource(b)) => a == b,
        (ImageSource::Render(a), ImageSource::Render(b)) => Arc::ptr_eq(a, b),
        (ImageSource::Image(a), ImageSource::Image(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Lets go of what drawing a picture kept: the pixels gpui read from a file
/// or a link (kept for the app's life otherwise) and its textures in every
/// window. Once the update under way is over: a window being updated is out
/// of the app's list, and `drop_image` would pass over it. One still drawn
/// elsewhere is read again there.
pub fn release(image: &ImageSource, cx: &mut App) {
    match image.clone() {
        ImageSource::Render(pixels) => cx.defer(move |cx| cx.drop_image(pixels, None)),
        ImageSource::Resource(resource) => cx.defer(move |cx| {
            // Not read yet, asking starts a read: dropped at once with its entry.
            if let Some(Ok(pixels)) = cx.fetch_asset::<ImgResourceLoader>(&resource) {
                cx.drop_image(pixels, None);
            }
            cx.remove_asset::<ImgResourceLoader>(&resource);
        }),
        ImageSource::Image(image) => image.remove_asset(cx),
        ImageSource::Custom(_) => {}
    }
}

/// The bytes of a picture's pixels, every frame.
pub fn bytes(image: &RenderImage) -> usize {
    (0..image.frame_count()).filter_map(|frame| image.as_bytes(frame)).map(<[u8]>::len).sum()
}

/// Pictures kept to be drawn again, by key: bounded in number and in the
/// bytes of their pixels, the one drawn longest ago let go of first, its
/// textures with it. Not one drawn in the last seconds: it is on the screen
/// and would be read again at once, and again.
pub struct Kept<K, V> {
    entries: HashMap<K, Entry<V>>,
    bytes: usize,
    most: usize,
    budget: usize,
    recent: Duration,
    tick: u64,
}

struct Entry<V> {
    value: V,
    /// None while it is read: never let go of, it is not yet anything.
    image: Option<Option<Arc<RenderImage>>>,
    used: Instant,
    /// The order of use: two at the same instant are still told apart.
    seq: u64,
}

impl<K: Hash + Eq + Clone, V: Clone> Kept<K, V> {
    pub fn new(most: usize, budget: usize) -> Self {
        Self { entries: HashMap::new(), bytes: 0, most, budget, recent: Duration::from_secs(2), tick: 0 }
    }

    pub fn get(&mut self, key: &K) -> Option<V> {
        let entry = self.entries.get_mut(key)?;
        self.tick += 1;
        (entry.used, entry.seq) = (Instant::now(), self.tick);
        Some(entry.value.clone())
    }

    /// Being read: taken by `get` until it is put in.
    pub fn reading(&mut self, key: K, value: V) {
        self.put(key, value, None);
    }

    /// Read, with its pixels if it has any. What it pushes out is given
    /// back, for its textures to be dropped.
    pub fn put_read(&mut self, key: K, value: V, image: Option<Arc<RenderImage>>) -> Vec<Arc<RenderImage>> {
        self.put(key.clone(), value, Some(image));
        let mut gone = Vec::new();
        loop {
            let held = self.entries.values().filter(|e| e.image.is_some()).count();
            if held <= self.most && self.bytes <= self.budget {
                break;
            }
            let now = Instant::now();
            // Over in bytes only, one with no pixels frees nothing.
            let any = held > self.most;
            let oldest = self
                .entries
                .iter()
                .filter(|(_, e)| matches!(e.image, Some(Some(_))) || (any && e.image.is_some()))
                .filter(|(k, e)| **k != key && now.duration_since(e.used) >= self.recent)
                .min_by_key(|(_, e)| e.seq)
                .map(|(k, _)| k.clone());
            let Some(oldest) = oldest else { break };
            if let Some(Entry { image: Some(Some(image)), .. }) = self.entries.remove(&oldest) {
                self.bytes -= bytes(&image);
                gone.push(image);
            }
        }
        gone
    }

    fn put(&mut self, key: K, value: V, image: Option<Option<Arc<RenderImage>>>) {
        if let Some(Entry { image: Some(Some(old)), .. }) = self.entries.get(&key) {
            self.bytes -= bytes(old);
        }
        if let Some(Some(image)) = &image {
            self.bytes += bytes(image);
        }
        self.tick += 1;
        self.entries.insert(key, Entry { value, image, used: Instant::now(), seq: self.tick });
    }
}

#[cfg(test)]
mod tests {
    use super::{Back, PictureView};
    use gpui_kit::{AppContext as _, px, size};

    #[gpui_kit::test]
    fn a_picture_zooms_from_where_it_fits_and_keeps_its_background(cx: &mut gpui_kit::TestAppContext) {
        let view = cx.new(PictureView::new);
        view.update(cx, |v, cx| {
            let image = gpui_kit::ImageSource::from(std::path::PathBuf::from("/a.png"));
            v.show(1, image, Some(size(px(200.), px(100.))), None, "PNG".into(), cx);
            v.room.set(gpui_kit::Bounds { origin: Default::default(), size: size(px(132.), px(500.)) });
            v.zoom_by(0., cx);
            assert_eq!(v.zoom, Some(0.5), "from fit, its scale there");
            v.zoom_by(1., cx);
            assert!((v.zoom.unwrap() - 0.55).abs() < 1e-4);
            v.zoom_to(Some(1000.), cx);
            assert_eq!(v.zoom, Some(super::MOST_ZOOM));
            // Two clicks: its own size around the pointer, what is there staying there.
            v.zoom_to(None, cx);
            assert_eq!(v.scale(), 0.5);
            v.zoom_around(1., gpui_kit::point(px(116.), px(250.)), cx);
            assert_eq!((v.zoom, v.scroll.offset().x), (Some(1.), px(-100.)), "its right edge still under the pointer");
            // Zoomed while it is held, it is dragged on from there.
            v.held = Some((gpui_kit::point(px(50.), px(50.)), v.scroll.offset()));
            v.zoom_around(2., gpui_kit::point(px(50.), px(50.)), cx);
            assert_eq!(v.held.unwrap().1, v.scroll.offset());
            v.zoom_to(None, cx);
            assert!(v.held.is_none());
            v.size = Some(size(px(200.), px(46800.)));
            v.zoom_by(-1., cx);
            assert!(v.zoom.unwrap() <= 0.0101, "no larger than it fits: {:?}", v.zoom);
            v.set_back(Back::Checker, cx);
        });
        let next = cx.new(PictureView::new);
        next.update(cx, |v, _| assert_eq!(v.back, Back::Checker, "the next one starts on it"));
        next.update(cx, |v, cx| v.set_back(Back::Theme, cx));
    }

    struct Host(gpui_kit::Entity<PictureView>);

    impl gpui_kit::Render for Host {
        fn render(&mut self, _: &mut gpui_kit::Window, _: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
            use gpui_kit::{ParentElement as _, Styled as _};
            gpui_kit::component::v_flex().size_full().child(gpui_kit::div().flex_1().min_h_0().child(self.0.clone()))
        }
    }

    #[gpui_kit::test]
    fn a_picture_taller_or_wider_than_its_room_fits_in_it_whole(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Bounds, Point, WindowBounds, WindowOptions};
        cx.update(gpui_kit::init);
        for (w, h) in [(1080, 2424), (2424, 600), (3000, 3000), (40, 30)] {
            let handle = crate::testing::open_window(cx, |cx| {
                let bounds = Bounds { origin: Point::default(), size: size(px(1500.), px(1000.)) };
                let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
                gpui_kit::open_window(options, cx, move |_, cx| {
                    let pixels = std::sync::Arc::new(gpui_kit::RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(w, h))]));
                    let own = Some(size(px(w as f32), px(h as f32)));
                    let view = cx.new(PictureView::new);
                    view.update(cx, |v, cx| v.show(1, gpui_kit::ImageSource::Render(pixels), own, own, "PNG".into(), cx));
                    cx.new(|_| Host(view))
                })
            })
            .0;
            for _ in 0..2 {
                cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
                cx.run_until_parked();
            }
            let (room, shown) = cx.update_window(handle, |_, window, _| (window.find("picture-scroll").bounds(), window.find("picture").bounds())).unwrap();
            assert!(room.bottom() <= px(1000.) && shown.top() >= room.top() && shown.bottom() <= room.bottom() && shown.left() >= room.left() && shown.right() <= room.right(), "{w}x{h}: {shown:?} within {room:?}");
            let ratio = shown.size.width / shown.size.height;
            assert!((ratio / (w as f32 / h as f32) - 1.).abs() < 0.01, "{w}x{h}: its sides kept, {shown:?}");
            assert!(shown.size.width <= px(w as f32 + 0.5), "no larger than its own size");
        }
    }

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let start = |length: f32| ((1000. - length) / 2.).max(16.);
        // From smaller than the room to larger, scrolled, and back.
        for (at, offset, before, after) in [(600., 0., 900., 1800.), (300., -700., 2500., 2750.), (500., -900., 3000., 2700.)] {
            let now = f32::from(super::kept_under(px(at), px(offset), px(1000.), px(before), px(after)));
            let (was, is) = ((at - offset - start(before)) / before, (at - now - start(after)) / after);
            assert!((was - is).abs() < 1e-4, "{was} of it under the pointer, then {is}");
        }
        assert_eq!(super::kept_under(px(900.), px(0.), px(1000.), px(500.), px(600.)), px(0.), "nothing to scroll: centered");
    }

    #[test]
    fn kept_pictures_stay_within_their_bytes_the_newest_and_those_on_screen_kept() {
        let picture = |side: u32| std::sync::Arc::new(gpui_kit::RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(side, side))]));
        let mut kept = super::Kept::new(3, 3 * 16 * 16 * 4);
        kept.recent = std::time::Duration::ZERO;
        kept.reading(0, "reading");
        for n in 1..=3 {
            assert!(kept.put_read(n, "read", Some(picture(16))).is_empty());
        }
        assert!(kept.put_read(9, "none there", None).len() == 1, "past the number, the oldest goes");
        assert_eq!(kept.get(&1), None);
        assert_eq!(kept.get(&0), Some("reading"), "one being read stays");
        let gone = kept.put_read(4, "large", Some(picture(32)));
        assert_eq!(gone.len(), 2, "past the bytes, the oldest with pixels go");
        assert_eq!(kept.get(&4), Some("large"));
        assert!(kept.put_read(5, "larger", Some(picture(64))).len() == 1);
        assert_eq!((kept.get(&5), kept.bytes), (Some("larger"), 64 * 64 * 4), "the newest stays, however large");

        kept.recent = std::time::Duration::from_secs(60);
        assert!(kept.put_read(6, "too", Some(picture(64))).is_empty(), "the one just drawn stays too");
    }
}
