//! The widget that draws the cards and, behind them, the preview.

use std::{path::PathBuf, rc::Rc};

use adw::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, prelude::*};

use crate::{
    loader::{Loaded, Loader},
    pixels::Pixels,
    search::Catalogue,
};

glib::wrapper! {
    pub struct Carousel(ObjectSubclass<imp::Carousel>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Carousel {
    pub fn new(catalogue: Rc<Catalogue>, loader: Loader, blur: bool) -> Self {
        let carousel: Self = glib::Object::new();
        carousel.imp().set_up(catalogue, loader, blur);
        carousel
    }

    /// Called when another image is selected, or none.
    pub fn connect_selected(&self, callback: impl Fn() + 'static) {
        self.imp().on_selected.replace(Some(Box::new(callback)));
    }

    /// Called when the central card is clicked.
    pub fn connect_activated(&self, callback: impl Fn() + 'static) {
        self.imp().on_activated.replace(Some(Box::new(callback)));
    }

    /// Shows only these images of the catalogue, without any animation.
    pub fn show_only(&self, images: Vec<usize>, selected: usize) {
        self.imp().show_only(images, selected);
    }

    pub fn count(&self) -> usize {
        self.imp().images.borrow().len()
    }

    /// The position among the images that are shown.
    pub fn selected(&self) -> usize {
        self.imp().selected.get()
    }

    /// The position in the catalogue.
    pub fn selected_image(&self) -> Option<usize> {
        self.imp().images.borrow().get(self.selected()).copied()
    }

    pub fn select(&self, position: usize) {
        self.imp().select(position);
    }

    pub fn move_by(&self, cards: isize) {
        self.select(self.selected().saturating_add_signed(cards));
    }

    pub fn set_blur(&self, blur: bool) {
        self.imp().set_blur(blur);
    }

    pub fn receive(&self, loaded: Loaded) {
        self.imp().receive(loaded);
    }
}

fn texture(pixels: Pixels) -> gdk::Texture {
    gdk::MemoryTexture::new(
        pixels.width as i32,
        pixels.height as i32,
        gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &glib::Bytes::from_owned(pixels.data),
        pixels.width as usize * 4,
    )
    .upcast()
}

mod imp {
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        time::Duration,
    };

    use super::*;
    use crate::{
        loader::DetailRequest,
        motion::{self, Motion},
        pixels::{self, CARD_ASPECT, CORNER_RADIUS},
        trace,
    };

    /// The carousel has to stay on an image this long to preview it.
    const SETTLE: Duration = Duration::from_millis(120);
    const FADE_SECONDS: f64 = 0.25;
    /// Where the centre of the cards is, from the top.
    const CENTRE: f64 = 0.50;
    /// Pixels of a touchpad that move one card.
    const TOUCHPAD_STEP: f64 = 50.0;

    struct Card {
        /// `None` if the image cannot be read.
        textures: Option<(gdk::Texture, gdk::Texture)>,
    }

    struct Detail {
        image: PathBuf,
        card: gdk::Texture,
        full: gdk::Texture,
    }

    type Callback = RefCell<Option<Box<dyn Fn()>>>;

    #[derive(Default)]
    pub struct Carousel {
        catalogue: RefCell<Rc<Catalogue>>,
        loader: RefCell<Option<Loader>>,
        blur: Cell<bool>,
        pub images: RefCell<Vec<usize>>,
        pub selected: Cell<usize>,
        pub on_selected: Callback,
        pub on_activated: Callback,

        motion: Cell<Motion>,
        cards: RefCell<HashMap<PathBuf, Card>>,
        detail: RefCell<Option<Detail>>,
        placeholder: RefCell<Option<gdk::Texture>>,

        backdrop: RefCell<Option<gdk::Texture>>,
        old_backdrop: RefCell<Option<gdk::Texture>>,
        /// From 0 to 1, how much of the new backdrop is visible.
        fade: Cell<f64>,
        /// The image the carousel has stopped on.
        settled: RefCell<Option<PathBuf>>,
        settle_timer: RefCell<Option<glib::SourceId>>,

        tick: RefCell<Option<gtk::TickCallbackId>>,
        last_frame: Cell<Option<i64>>,
        scrolled: Cell<f64>,
        was_complete: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Carousel {
        const NAME: &'static str = "MindoCarousel";
        type Type = super::Carousel;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Carousel {
        fn constructed(&self) {
            self.parent_constructed();
            let widget = self.obj();
            widget.set_overflow(gtk::Overflow::Hidden);

            let click = gtk::GestureClick::new();
            click.connect_released(glib::clone!(
                #[weak]
                widget,
                move |_, _, x, y| widget.imp().click(x, y)
            ));
            widget.add_controller(click);

            let scroll =
                gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
            scroll.connect_scroll(glib::clone!(
                #[weak]
                widget,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |controller, dx, dy| {
                    let wheel = controller.unit() == gdk::ScrollUnit::Wheel;
                    let distance = if dx.abs() > dy.abs() { dx } else { dy };
                    let step = if wheel { 1.0 } else { TOUCHPAD_STEP };
                    widget.imp().scroll(distance / step);
                    glib::Propagation::Stop
                }
            ));
            widget.add_controller(scroll);
        }

        fn dispose(&self) {
            if let Some(timer) = self.settle_timer.take() {
                timer.remove();
            }
            if let Some(tick) = self.tick.take() {
                tick.remove();
            }
        }
    }

    impl WidgetImpl for Carousel {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            // The detail depends on the size of the window.
            self.settle_soon();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            self.draw_backdrop(snapshot, width, height);

            let card_width = card_width(width, height);
            let (images, catalogue) = (self.images.borrow(), self.catalogue.borrow());
            let (cards, detail) = (self.cards.borrow(), self.detail.borrow());
            let placeholder = self.placeholder.borrow();
            let position = self.motion.get().position();
            let mut complete = true;
            for index in motion::drawing_order(position, images.len()) {
                let place = motion::place(index as f64 - position);
                if place.opacity <= 0.0 {
                    continue;
                }
                let image = &catalogue.images()[images[index]];
                let card = cards.get(image);
                complete &= card.is_some();
                let texture = match (&*detail, card) {
                    (Some(detail), _) if detail.image == *image => Some(&detail.card),
                    (_, Some(Card { textures: Some((card, _)) })) => Some(card),
                    _ => placeholder.as_ref(),
                };
                let Some(texture) = texture else { continue };

                snapshot.save();
                let centre = (width / 2.0 + place.x * card_width, height * CENTRE);
                snapshot.translate(&graphene::Point::new(centre.0 as f32, centre.1 as f32));
                snapshot.perspective((card_width * 2.4) as f32);
                snapshot.rotate_3d(place.angle as f32, &graphene::Vec3::y_axis());
                snapshot.scale(place.scale as f32, place.scale as f32);
                let (w, h) = (card_width as f32, (card_width / CARD_ASPECT) as f32);
                let area = graphene::Rect::new(-w / 2.0, -h / 2.0, w, h);
                // Sets the central card apart from a preview without blur.
                let emphasis = (1.0 - (index as f64 - position).abs()) as f32;
                let outline = gsk::RoundedRect::from_rect(area, w * CORNER_RADIUS as f32);
                if emphasis > 0.0 {
                    let shadow = gdk::RGBA::new(0.0, 0.0, 0.0, 0.6 * emphasis);
                    snapshot.append_outset_shadow(&outline, &shadow, 0.0, 8.0, 0.0, 36.0);
                }
                snapshot.push_opacity(place.opacity);
                snapshot.append_scaled_texture(texture, gsk::ScalingFilter::Linear, &area);
                snapshot.pop();
                if emphasis > 0.0 {
                    let light = gdk::RGBA::new(1.0, 1.0, 1.0, 0.85 * emphasis);
                    snapshot.append_border(&outline, &[2.0; 4], &[light; 4]);
                }
                snapshot.restore();
            }
            if complete && !images.is_empty() && !self.was_complete.replace(true) {
                trace::when_presented(&*widget, "complete");
            }
        }
    }

    impl Carousel {
        pub fn set_up(&self, catalogue: Rc<Catalogue>, loader: Loader, blur: bool) {
            self.catalogue.replace(catalogue);
            self.loader.replace(Some(loader));
            self.blur.set(blur);
            self.placeholder.replace(Some(texture(pixels::placeholder())));
        }

        pub fn show_only(&self, images: Vec<usize>, selected: usize) {
            let selected = selected.min(images.len().saturating_sub(1));
            self.images.replace(images);
            self.selected.set(selected);
            self.motion.set(Motion::at(selected));
            self.selection_changed();
        }

        pub fn select(&self, position: usize) {
            let Some(last) = self.images.borrow().len().checked_sub(1) else { return };
            let position = position.min(last);
            if self.selected.replace(position) == position {
                return;
            }
            let mut motion = self.motion.get();
            if self.obj().settings().is_gtk_enable_animations() {
                motion.go_to(position);
            } else {
                motion = Motion::at(position);
            }
            self.motion.set(motion);
            self.selection_changed();
        }

        pub fn set_blur(&self, blur: bool) {
            self.blur.set(blur);
            self.update_backdrop();
        }

        pub fn receive(&self, loaded: Loaded) {
            match loaded {
                Loaded::Card { image, pixels } => {
                    // Asked for twice. Another texture would restart the fade.
                    if self.cards.borrow().contains_key(&image) {
                        return;
                    }
                    let textures = pixels.map(|p| (texture(p.card), texture(p.blurred)));
                    self.cards.borrow_mut().insert(image, Card { textures });
                }
                Loaded::Detail { image, pixels } => {
                    // The user may have moved on.
                    if self.settled.borrow().as_ref() != Some(&image) {
                        return;
                    }
                    self.detail.replace(pixels.map(|pixels| Detail {
                        image,
                        card: texture(pixels.card),
                        full: texture(pixels.full),
                    }));
                }
            }
            self.update_backdrop();
            self.obj().queue_draw();
        }

        fn selected_path(&self) -> Option<PathBuf> {
            let image = *self.images.borrow().get(self.selected.get())?;
            Some(self.catalogue.borrow().images()[image].clone())
        }

        fn selection_changed(&self) {
            self.request_cards();
            self.settle_soon();
            self.animate();
            self.obj().queue_draw();
            if let Some(callback) = &*self.on_selected.borrow() {
                callback();
            }
        }

        /// Keeps the cards around the selected one and forgets the rest.
        fn request_cards(&self) {
            let (images, catalogue) = (self.images.borrow(), self.catalogue.borrow());
            let nearby: Vec<_> = motion::neighbours(self.selected.get(), images.len())
                .into_iter()
                .map(|index| &catalogue.images()[images[index]])
                .collect();
            let mut cards = self.cards.borrow_mut();
            cards.retain(|image, _| nearby.contains(&image));
            let missing = nearby.into_iter().filter(|image| !cards.contains_key(*image));
            if let Some(loader) = &*self.loader.borrow() {
                loader.request_cards(missing.cloned().collect());
            }
        }

        fn settle_soon(&self) {
            if let Some(timer) = self.settle_timer.take() {
                timer.remove();
            }
            let widget = self.obj();
            let timer = glib::timeout_add_local_once(
                SETTLE,
                glib::clone!(
                    #[weak]
                    widget,
                    move || {
                        widget.imp().settle_timer.take();
                        widget.imp().settle();
                    }
                ),
            );
            self.settle_timer.replace(Some(timer));
        }

        fn settle(&self) {
            let widget = self.obj();
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            let scale = widget.native().and_then(|n| n.surface()).map_or(1.0, |s| s.scale());
            let image = self.selected_path();
            self.settled.replace(image.clone());
            let pixels = |length: f64| (length * scale).round() as u32;
            let request = image.filter(|_| width > 0.0 && height > 0.0).map(|image| {
                let card_width = pixels(card_width(width, height));
                DetailRequest { image, card_width, monitor: (pixels(width), pixels(height)) }
            });
            if let Some(loader) = &*self.loader.borrow() {
                loader.request_detail(request);
            }
            self.update_backdrop();
        }

        /// Fades to the preview of the settled image, if it is ready.
        fn update_backdrop(&self) {
            let Some(image) = self.settled.borrow().clone() else { return };
            let new = if self.blur.get() {
                let cards = self.cards.borrow();
                cards.get(&image).and_then(|card| Some(card.textures.as_ref()?.1.clone()))
            } else {
                let detail = self.detail.borrow();
                detail.as_ref().filter(|detail| detail.image == image).map(|d| d.full.clone())
            };
            let Some(new) = new else { return };
            if self.backdrop.borrow().as_ref() == Some(&new) {
                return;
            }
            let old = self.backdrop.replace(Some(new));
            self.fade.set(if old.is_some() { 0.0 } else { 1.0 });
            self.old_backdrop.replace(old);
            self.animate();
            self.obj().queue_draw();
        }

        fn draw_backdrop(&self, snapshot: &gtk::Snapshot, width: f64, height: f64) {
            let area = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            snapshot.append_color(&gdk::RGBA::new(0.07, 0.07, 0.08, 1.0), &area);
            let draw = |texture: &gdk::Texture| {
                let (w, h) = (f64::from(texture.width()), f64::from(texture.height()));
                let scale = (width / w).max(height / h);
                let (w, h) = (w * scale, h * scale);
                let (x, y) = ((width - w) / 2.0, (height - h) / 2.0);
                let area = graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
                snapshot.append_texture(texture, &area);
            };
            if let Some(old) = &*self.old_backdrop.borrow() {
                draw(old);
            }
            if let Some(new) = &*self.backdrop.borrow() {
                snapshot.push_opacity(self.fade.get());
                draw(new);
                snapshot.pop();
            }
            // The text above and below has to be readable on any image.
            let shade =
                |offset, alpha| gsk::ColorStop::new(offset, gdk::RGBA::new(0.0, 0.0, 0.0, alpha));
            let stops = [shade(0.0, 0.62), shade(0.30, 0.22), shade(0.66, 0.22), shade(1.0, 0.72)];
            let bottom = graphene::Point::new(0.0, height as f32);
            snapshot.append_linear_gradient(&area, &graphene::Point::zero(), &bottom, &stops);
        }

        fn is_animating(&self) -> bool {
            self.motion.get().is_moving() || self.old_backdrop.borrow().is_some()
        }

        /// Frames are only requested while something moves.
        fn animate(&self) {
            if self.tick.borrow().is_some() || !self.is_animating() {
                return;
            }
            self.last_frame.set(None);
            trace::event("animation starts");
            let tick = self.obj().add_tick_callback(|widget, clock| widget.imp().advance(clock));
            self.tick.replace(Some(tick));
        }

        fn advance(&self, clock: &gdk::FrameClock) -> glib::ControlFlow {
            trace::frame(clock);
            let now = clock.frame_time();
            let last = self.last_frame.replace(Some(now)).unwrap_or(now - 16_667);
            let seconds = ((now - last) as f64 / 1e6).min(0.1);

            let mut motion = self.motion.get();
            motion.advance(seconds);
            self.motion.set(motion);

            let fade = (self.fade.get() + seconds / FADE_SECONDS).min(1.0);
            self.fade.set(fade);
            if fade >= 1.0 {
                self.old_backdrop.take();
            }
            self.obj().queue_draw();
            if self.is_animating() {
                return glib::ControlFlow::Continue;
            }
            trace::event("animation ends");
            self.tick.take();
            glib::ControlFlow::Break
        }

        fn scroll(&self, cards: f64) {
            let total = self.scrolled.get() + cards;
            self.scrolled.set(total.fract());
            if total.abs() >= 1.0 {
                self.obj().move_by(total.trunc() as isize);
            }
        }

        fn click(&self, x: f64, y: f64) {
            let widget = self.obj();
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            let card_width = card_width(width, height);
            let point = ((x - width / 2.0) / card_width, (y - height * CENTRE) / card_width);
            let position = self.motion.get().position();
            match motion::card_at(point, position, self.images.borrow().len()) {
                Some(card) if card == self.selected.get() => {
                    if let Some(callback) = &*self.on_activated.borrow() {
                        callback();
                    }
                }
                Some(card) => self.select(card),
                None => {}
            }
        }
    }

    fn card_width(width: f64, height: f64) -> f64 {
        (width * 0.34).min(height * 0.40 * CARD_ASPECT)
    }
}
