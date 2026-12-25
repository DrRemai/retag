//! The boxes for the values, in sections that open and close.
use crate::fields::{self as f, FIELDS, Field, GROUPS};
use super::widgets::{button, icon, icon_button, outlined, toggle};
use gtk::prelude::*;

pub enum Input {
    Line(gtk::Entry),
    Text(gtk::TextView, gtk::Label),
}
pub struct FieldBox {
    pub field: &'static Field,
    pub root: gtk::Box,
    pub input: Input,
    /// Undoes the change, or removes the value when there is no change
    pub reset: gtk::Button,
    pub calendar: Option<gtk::Calendar>,
    message: gtk::Label,
}
/// How a box looks: which text stands in for a value, and what is wrong with it
pub struct Look<'a> {
    pub edited: bool,
    pub can_reset: bool,
    pub placeholder: &'a str,
    /// The placeholder says something about the photos, so it stays in sight
    pub telling: bool,
    pub message: &'a str,
}

impl FieldBox {
    fn new(field: &'static Field) -> Self {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let input = if field.key == "caption" {
            let view = gtk::TextView::builder().accepts_tab(false).wrap_mode(gtk::WrapMode::WordChar).hexpand(true).top_margin(14).bottom_margin(12).left_margin(16).right_margin(4).build();
            let scroll = gtk::ScrolledWindow::builder().child(&view).hscrollbar_policy(gtk::PolicyType::Never).min_content_height(80).max_content_height(200).propagate_natural_height(true).build();
            let empty = gtk::Label::builder().halign(gtk::Align::Start).valign(gtk::Align::Start).can_target(false).css_classes(["placeholder"]).build();
            let both = gtk::Overlay::builder().child(&scroll).build();
            both.add_overlay(&empty);
            line.append(&both);
            Input::Text(view, empty)
        } else {
            let entry = gtk::Entry::builder().hexpand(true).width_chars(4).build();
            line.append(&entry);
            Input::Line(entry)
        };
        let reset = icon_button("close", "");
        line.append(&reset);
        let calendar = (field.key == "date").then(|| {
            let days = gtk::Calendar::new();
            let popover = gtk::Popover::builder().child(&days).has_arrow(false).build();
            popover.set_halign(gtk::Align::End);
            line.append(&gtk::MenuButton::builder().child(&icon("calendar-month")).popover(&popover).valign(gtk::Align::Center).css_classes(["pick-day"]).tooltip_text("Pick a day").build());
            days
        });
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).css_classes(["field"]).build();
        let message = gtk::Label::builder().xalign(0.0).wrap(true).visible(false).css_classes(["msg"]).build();
        let (outline, label) = outlined(field.label, &line);
        root.append(&outline);
        root.append(&message);
        let me = Self { field, root, input, reset, calendar, message };
        label.set_mnemonic_widget(Some(me.widget()));
        me
    }
    pub fn text(&self) -> String {
        match &self.input {
            Input::Line(e) => e.text().into(),
            Input::Text(v, _) => {
                let b = v.buffer();
                b.text(&b.start_iter(), &b.end_iter(), false).into()
            }
        }
    }
    pub fn set_text(&self, text: &str) {
        if self.text() != text {
            match &self.input {
                Input::Line(e) => e.set_text(text),
                Input::Text(v, _) => v.buffer().set_text(text),
            }
        }
    }
    pub fn focus(&self) {
        match &self.input {
            Input::Line(e) => e.grab_focus(),
            Input::Text(v, _) => v.grab_focus(),
        };
    }
    pub fn widget(&self) -> &gtk::Widget {
        match &self.input {
            Input::Line(e) => e.upcast_ref(),
            Input::Text(v, _) => v.upcast_ref(),
        }
    }
    pub fn look(&self, look: &Look) {
        let (name, tip) = if look.edited { ("retag-undo-symbolic", "Undo this change (Escape)") } else { ("retag-close-symbolic", "Remove from the photos (Ctrl+Delete)") };
        self.reset.set_visible(look.can_reset);
        self.reset.set_icon_name(name);
        self.reset.set_tooltip_text(Some(tip));
        self.reset.update_property(&[gtk::accessible::Property::Label(&format!("{} {}", if look.edited { "Undo change to" } else { "Remove" }, self.field.label))]);
        let empty = self.text().is_empty();
        match &self.input {
            Input::Line(e) => e.set_placeholder_text(Some(look.placeholder)),
            Input::Text(_, l) => {
                l.set_text(look.placeholder);
                l.set_visible(empty);
            }
        }
        let wrong = !look.message.is_empty();
        toggle(&self.root, "float", !empty || look.telling);
        toggle(&self.root, "edited", look.edited);
        toggle(&self.root, "invalid", wrong);
        self.message.set_text(look.message);
        self.message.set_visible(wrong);
        self.widget().update_state(&[gtk::accessible::State::Invalid(if wrong { gtk::AccessibleInvalidState::True } else { gtk::AccessibleInvalidState::False })]);
        self.widget().update_property(&[gtk::accessible::Property::Description(if wrong { look.message } else { look.placeholder })]);
    }
}

pub struct Section {
    pub id: &'static str,
    pub root: gtk::Box,
    pub head: gtk::Button,
    body: gtk::Revealer,
    pub summary: gtk::Label,
    pub badge: gtk::Label,
    pub save: gtk::Button,
}
impl Section {
    pub fn is_open(&self) -> bool {
        self.body.reveals_child()
    }
    pub fn set_open(&self, open: bool) {
        self.body.set_reveal_child(open);
        toggle(&self.root, "open", open);
        self.head.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
    }
}
pub struct Form {
    pub root: gtk::Box,
    pub fields: Vec<FieldBox>,
    pub sections: Vec<Section>,
    pub map: gtk::Button,
}
pub fn group_icon(id: &str) -> &'static str {
    match id {
        "camera" => "photo-camera",
        "lens" => "camera",
        "exposure" => "shutter-speed",
        "date" => "calendar-month",
        "place" => "location-on",
        "about" => "notes",
        _ => "copyright",
    }
}

impl Form {
    pub fn new() -> Self {
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["groups"]).build();
        let map = button("tonal", Some("map"), "Pick on map");
        let mut fields = Vec::new();
        let mut sections = Vec::new();
        for g in &GROUPS {
            let grid = gtk::Grid::builder().row_spacing(8).column_spacing(12).column_homogeneous(true).css_classes(["fields"]).build();
            let (mut col, mut row) = (0, 0);
            for field in FIELDS.iter().filter(|x| x.group == g.id) {
                let b = FieldBox::new(field);
                if field.wide && col == 1 {
                    (col, row) = (0, row + 1);
                }
                grid.attach(&b.root, col, row, if field.wide { 2 } else { 1 }, 1);
                (col, row) = if field.wide || col == 1 { (0, row + 1) } else { (1, row) };
                fields.push(b);
            }
            let save = button("text", Some("bookmark-add"), "Save as preset");
            save.set_halign(gtk::Align::End);
            save.set_hexpand(true);
            save.set_tooltip_text(Some(&format!("Save the {} values as a preset", g.label.to_lowercase())));
            let actions = gtk::Box::builder().spacing(4).css_classes(["group-actions"]).build();
            if g.id == "place" {
                actions.append(&map);
            }
            actions.append(&save);
            let inside = gtk::Box::new(gtk::Orientation::Vertical, 0);
            inside.append(&grid);
            inside.append(&actions);
            let body = gtk::Revealer::builder().child(&inside).transition_type(gtk::RevealerTransitionType::SlideDown).transition_duration(250).build();

            let summary = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["summary"]).build();
            let badge = gtk::Label::builder().valign(gtk::Align::Center).css_classes(["badge"]).visible(false).build();
            let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
            text.append(&gtk::Label::builder().label(g.label).xalign(0.0).css_classes(["title"]).build());
            text.append(&summary);
            let chevron = icon("keyboard-arrow-down");
            chevron.add_css_class("chevron");
            let line = gtk::Box::builder().spacing(16).build();
            for w in [icon(group_icon(g.id)).upcast_ref::<gtk::Widget>(), text.upcast_ref(), badge.upcast_ref(), chevron.upcast_ref()] {
                line.append(w);
            }
            let head = gtk::Button::builder().child(&line).css_classes(["group-head"]).build();
            head.update_relation(&[gtk::accessible::Relation::Controls(&[body.upcast_ref()])]);
            let section = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
            section.append(&head);
            section.append(&body);
            root.append(&section);
            sections.push(Section { id: g.id, root: section, head, body, summary, badge, save });
        }
        Self { root, fields, sections, map }
    }
    pub fn field(&self, key: &str) -> &FieldBox {
        self.fields.iter().find(|b| b.field.key == key).expect("every field has a box")
    }
}
impl Default for Form {
    fn default() -> Self {
        Self::new()
    }
}

/// The values that sum up a section in one line, each with its way of being written
pub fn summary_keys(group: &str) -> &'static [&'static str] {
    match group {
        "camera" => &["make", "model"],
        "lens" => &["lensModel", "focalLength"],
        "exposure" => &["fNumber", "exposureTime", "iso"],
        "date" => &["date", "shift"],
        "place" => &["sublocation", "city", "country"],
        "about" => &["title", "keywords", "addKeywords"],
        _ => &["artist", "copyright"],
    }
}
pub fn in_words(key: &str, v: &str) -> String {
    match key {
        "focalLength" => format!("{v} mm"),
        "fNumber" => format!("f/{v}"),
        "exposureTime" => format!("{v} s"),
        "iso" => format!("ISO {v}"),
        "shift" => format!("moved by {v}"),
        "addKeywords" => format!("+ {v}"),
        "date" => f::parse_date(v).and_then(|t| gtk::glib::DateTime::from_unix_utc(t).ok()?.format("%-d %b %Y, %H:%M").ok()).map_or_else(|| v.into(), Into::into),
        _ => v.into(),
    }
}
