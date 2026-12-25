//! Parts that GTK does not have in this shape.
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::{Cell, RefCell};

pub fn icon(name: &str) -> gtk::Image {
    gtk::Image::from_icon_name(&format!("retag-{name}-symbolic"))
}
pub fn icon_button(name: &str, label: &str) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(format!("retag-{name}-symbolic")).tooltip_text(label).valign(gtk::Align::Center).css_classes(["iconbtn"]).build();
    b.update_property(&[gtk::accessible::Property::Label(label)]);
    b
}
/// An icon, if there is one, and words
pub fn inside(name: Option<&str>, text: &str, gap: i32) -> gtk::Box {
    let b = gtk::Box::builder().spacing(gap).build();
    if let Some(name) = name {
        b.append(&icon(name));
    }
    b.append(&gtk::Label::new(Some(text)));
    b
}
/// `kind` is filled, tonal or text
pub fn button(kind: &str, name: Option<&str>, text: &str) -> gtk::Button {
    let inside = inside(name, text, 8);
    inside.set_halign(gtk::Align::Center);
    let b = gtk::Button::builder().child(&inside).valign(gtk::Align::Center).css_classes(["btn", kind]).build();
    if name.is_some() {
        b.add_css_class("with-icon");
    }
    b
}
fn words(b: &gtk::Button) -> Option<gtk::Label> {
    b.child()?.last_child().and_downcast()
}
pub fn text_of(b: &gtk::Button) -> String {
    words(b).map_or(String::new(), |l| l.text().into())
}
pub fn set_text(b: &gtk::Button, text: &str) {
    if let Some(l) = words(b) {
        l.set_text(text);
    }
}
pub fn toggle(w: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on { w.add_css_class(class) } else { w.remove_css_class(class) }
}

/// What a menu button opens: one line per action of the window
pub fn menu(items: &[(Option<&str>, &str, &str)]) -> gtk::Popover {
    let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["menu-items"]).build();
    let menu = gtk::Popover::builder().child(&list).has_arrow(false).accessible_role(gtk::AccessibleRole::Menu).build();
    for (name, text, action) in items {
        let b = gtk::Button::builder().child(&inside(*name, text, 12)).action_name(*action).accessible_role(gtk::AccessibleRole::MenuItem).build();
        b.connect_clicked(glib::clone!(#[weak] menu, move |_| menu.popdown()));
        list.append(&b);
    }
    menu
}

/// A dropdown whose list marks the current choice in front. Names of any length are shortened in the middle, others need their full width.
pub fn dropdown(names: &gtk::StringList, any_length: bool) -> gtk::DropDown {
    let cut = if any_length { gtk::pango::EllipsizeMode::Middle } else { gtk::pango::EllipsizeMode::None };
    let factory = |mark: bool| {
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(move |_, o| {
            let line = gtk::Box::builder().spacing(12).build();
            if mark {
                line.append(&icon("check"));
            }
            line.append(&gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(cut).build());
            o.downcast_ref::<gtk::ListItem>().expect("a line of the list").set_child(Some(&line));
        });
        f.connect_bind(|_, o| {
            let item = o.downcast_ref::<gtk::ListItem>().expect("a line of the list");
            let text = item.item().and_downcast::<gtk::StringObject>().map(|s| s.string());
            if let Some(label) = item.child().and_then(|c| c.last_child()).and_downcast::<gtk::Label>() {
                label.set_text(text.as_deref().unwrap_or(""));
            }
        });
        f
    };
    gtk::DropDown::builder().model(names).factory(&factory(false)).list_factory(&factory(true)).build()
}

/// Puts a name on the outline of a field. What it returns belongs inside something of the class `field`, or is given that class.
pub fn outlined(name: &str, line: &impl IsA<gtk::Widget>) -> (gtk::Overlay, gtk::Label) {
    line.add_css_class("box");
    let label = gtk::Label::builder().label(name).halign(gtk::Align::Start).valign(gtk::Align::Start).can_target(false).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["field-name"]).build();
    let o = gtk::Overlay::builder().child(line).build();
    o.add_overlay(&label);
    (o, label)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Frame {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub size: Cell<i32>,
        /// The picture as it was last drawn without a graphics card, and what it was made from
        ready: RefCell<Option<(gdk::Texture, (f32, f32, f64), gdk::Texture)>>,
    }
    impl Frame {
        /// Without a graphics card, shrinking the pictures takes most of the time of every frame. So each is shrunk once and kept.
        fn shrunk(&self, renderer: &gsk::Renderer, from: &gdk::Texture, w: f32, h: f32, scale: f64) -> gdk::Texture {
            let mut ready = self.ready.borrow_mut();
            if let Some((made_from, size, t)) = ready.as_ref() && made_from == from && *size == (w, h, scale) {
                return t.clone();
            }
            let s = gtk::Snapshot::new();
            s.scale(scale as f32, scale as f32);
            Self::draw(&s, from, &graphene::Rect::new(0.0, 0.0, w, h));
            let area = graphene::Rect::new(0.0, 0.0, (w * scale as f32).round(), (h * scale as f32).round());
            let t = s.to_node().map_or_else(|| from.clone(), |node| renderer.render_texture(node, Some(&area)));
            *ready = Some((from.clone(), (w, h, scale), t.clone()));
            t
        }
        fn draw(snapshot: &gtk::Snapshot, t: &gdk::Texture, area: &graphene::Rect) {
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(*area, 8.0));
            snapshot.append_scaled_texture(t, gsk::ScalingFilter::Trilinear, area);
            snapshot.pop();
        }
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Frame {
        const NAME: &'static str = "RetagFrame";
        type Type = super::Frame;
        type ParentType = gtk::Widget;
        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }
    impl ObjectImpl for Frame {}
    impl WidgetImpl for Frame {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            // The tile around it adds 8 on either side
            let n = if orientation == gtk::Orientation::Horizontal { self.size.get() - 16 } else { self.size.get() * 4 / 5 };
            (n.max(0), n.max(0), -1, -1)
        }
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let texture = self.texture.borrow();
            let Some(t) = texture.as_ref() else { return };
            let (width, height) = (self.obj().width() as f32, self.obj().height() as f32);
            let scale = (width / t.width() as f32).min(height / t.height() as f32);
            let (w, h) = ((t.width() as f32 * scale).round(), (t.height() as f32 * scale).round());
            let area = graphene::Rect::new(((width - w) / 2.0).round(), ((height - h) / 2.0).round(), w, h);
            let native = self.obj().native();
            match native.as_ref().and_then(|n| Some((n.renderer()?, n.surface()?.scale()))) {
                Some((renderer, scale)) if renderer.is::<gsk::CairoRenderer>() => snapshot.append_texture(&self.shrunk(&renderer, t, w, h, scale), &area),
                _ => Self::draw(snapshot, t, &area),
            }
        }
    }

    #[derive(Default)]
    pub struct Wrap;
    impl Wrap {
        /// Places the children in lines like words, and returns the height
        fn place(widget: &gtk::Widget, width: i32, mut at: impl FnMut(&gtk::Widget, i32, i32, i32, i32)) -> i32 {
            const GAP: i32 = 8;
            let (mut x, mut y, mut line) = (0, 0, 0);
            let mut next = widget.first_child();
            while let Some(c) = next {
                next = c.next_sibling();
                if !c.should_layout() {
                    continue;
                }
                let w = c.measure(gtk::Orientation::Horizontal, -1).1.min(width);
                let h = c.measure(gtk::Orientation::Vertical, w).1;
                if x > 0 && x + w > width {
                    (x, y, line) = (0, y + line + GAP, 0);
                }
                at(&c, x, y, w, h);
                (x, line) = (x + w + GAP, line.max(h));
            }
            y + line
        }
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Wrap {
        const NAME: &'static str = "RetagWrap";
        type Type = super::Wrap;
        type ParentType = gtk::LayoutManager;
    }
    impl ObjectImpl for Wrap {}
    impl LayoutManagerImpl for Wrap {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }
        fn measure(&self, widget: &gtk::Widget, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                return (0, 0, -1, -1);
            }
            let h = Self::place(widget, if for_size < 0 { i32::MAX / 2 } else { for_size }, |_, _, _, _, _| {});
            (h, h, -1, -1)
        }
        fn allocate(&self, widget: &gtk::Widget, width: i32, _: i32, _: i32) {
            let right_to_left = widget.direction() == gtk::TextDirection::Rtl;
            Self::place(widget, width, |c, x, y, w, h| c.size_allocate(&gtk::Allocation::new(if right_to_left { width - x - w } else { x }, y, w, h), -1));
        }
    }

    /// Asks for a certain size for its only child, and makes do with less. A size of 0 leaves it to the child.
    #[derive(Default)]
    pub struct Ideal {
        pub width: Cell<i32>,
        pub height: Cell<i32>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Ideal {
        const NAME: &'static str = "RetagIdeal";
        type Type = super::Ideal;
        type ParentType = gtk::LayoutManager;
    }
    impl ObjectImpl for Ideal {}
    impl LayoutManagerImpl for Ideal {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }
        fn measure(&self, widget: &gtk::Widget, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = widget.first_child() else { return (0, 0, -1, -1) };
            let across = orientation == gtk::Orientation::Horizontal;
            // A narrow window must not grow for a dialog
            let least = child.measure(gtk::Orientation::Horizontal, -1).0;
            let (min, natural, _, _) = child.measure(orientation, if across || for_size < 0 { for_size } else { for_size.max(least) });
            let ideal = if across { self.width.get() } else { self.height.get() };
            let natural = if ideal > 0 { ideal.max(min) } else { natural };
            (if across { 0 } else { min }, natural, -1, -1)
        }
        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _: i32) {
            if let Some(c) = widget.first_child() {
                c.allocate(width.max(c.measure(gtk::Orientation::Horizontal, -1).0), height, -1, None);
            }
        }
    }
}

glib::wrapper! {
    /// A photo with round corners, as large as fits
    pub struct Frame(ObjectSubclass<imp::Frame>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl Default for Frame {
    fn default() -> Self {
        glib::Object::new()
    }
}
impl Frame {
    pub fn set_size(&self, size: i32) {
        self.imp().size.set(size);
        self.queue_resize();
    }
    pub fn set_texture(&self, texture: Option<gdk::Texture>) {
        self.imp().texture.replace(texture);
        self.queue_draw();
    }
}
glib::wrapper! {
    pub struct Wrap(ObjectSubclass<imp::Wrap>) @extends gtk::LayoutManager;
}
impl Default for Wrap {
    fn default() -> Self {
        glib::Object::new()
    }
}
glib::wrapper! {
    pub struct Ideal(ObjectSubclass<imp::Ideal>) @extends gtk::LayoutManager;
}
fn ideal(inside: &impl IsA<gtk::Widget>, width: i32, height: i32) -> gtk::Box {
    let layout: Ideal = glib::Object::new();
    layout.imp().width.set(width);
    layout.imp().height.set(height);
    let b = gtk::Box::builder().build();
    b.append(inside);
    b.set_layout_manager(Some(layout));
    b
}
/// Puts a widget in the middle, as wide as asked for if there is room
pub fn centred(inside: &impl IsA<gtk::Widget>, width: i32) -> gtk::Box {
    let b = ideal(inside, width, 0);
    b.set_halign(gtk::Align::Center);
    b.set_valign(gtk::Align::Center);
    b.set_hexpand(true);
    b.set_vexpand(true);
    b
}
/// As high as asked for if there is room
pub fn as_high(inside: &impl IsA<gtk::Widget>, height: i32) -> gtk::Box {
    ideal(inside, 0, height)
}
