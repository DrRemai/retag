//! The boxes for the values, in sections that open and close.
use crate::fields::{self as f, FIELDS, Field, GROUPS};
use gtk::prelude::*;

pub enum Input {
    Line(gtk::Entry),
    Text(gtk::TextView, gtk::Button),
}
pub struct FieldBox {
    pub field: &'static Field,
    pub root: gtk::Box,
    pub input: Input,
    pub calendar: Option<gtk::Calendar>,
    message: gtk::Label,
}
/// How a box looks: which text stands in for a value, and what is wrong with it
pub struct Look<'a> {
    pub edited: bool,
    pub can_reset: bool,
    pub placeholder: &'a str,
    pub message: &'a str,
    pub wrong: bool,
}

impl FieldBox {
    fn new(field: &'static Field) -> Self {
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).hexpand(true).css_classes(["retag-field"]).build();
        let label = gtk::Label::builder().label(field.label).xalign(0.0).hexpand(true).css_classes(["caption"]).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let message = gtk::Label::builder().xalign(0.0).wrap(true).visible(false).css_classes(["caption"]).build();
        let mut calendar = None;
        let input = if field.key == "caption" {
            let view = gtk::TextView::builder().accepts_tab(false).wrap_mode(gtk::WrapMode::WordChar).top_margin(6).bottom_margin(6).left_margin(8).right_margin(8).build();
            let scroll = gtk::ScrolledWindow::builder().child(&view).has_frame(true).min_content_height(64).max_content_height(160).propagate_natural_height(true).build();
            let button = gtk::Button::builder().css_classes(["flat"]).build();
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            label.set_mnemonic_widget(Some(&view));
            row.append(&label);
            row.append(&button);
            root.append(&row);
            root.append(&scroll);
            Input::Text(view, button)
        } else {
            let entry = gtk::Entry::builder().hexpand(true).width_chars(8).build();
            label.set_mnemonic_widget(Some(&entry));
            root.append(&label);
            if field.key == "date" {
                let days = gtk::Calendar::new();
                let popover = gtk::Popover::builder().child(&days).build();
                let button = gtk::MenuButton::builder().icon_name("x-office-calendar-symbolic").popover(&popover).tooltip_text("Pick a day").build();
                let row = gtk::Box::builder().css_classes(["linked"]).build();
                row.append(&entry);
                row.append(&button);
                root.append(&row);
                calendar = Some(days);
            } else {
                root.append(&entry);
            }
            Input::Line(entry)
        };
        root.append(&message);
        Self { field, root, input, calendar, message }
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
        let (icon, tip) = if look.edited { ("edit-undo-symbolic", "Undo this change (Escape)") } else { ("edit-clear-symbolic", "Remove from the photos (Ctrl+Delete)") };
        let icon = look.can_reset.then_some(icon);
        let mut message = look.message;
        match &self.input {
            Input::Line(e) => {
                e.set_placeholder_text(Some(look.placeholder));
                if e.icon_name(gtk::EntryIconPosition::Secondary).as_deref() != icon {
                    e.set_icon_from_icon_name(gtk::EntryIconPosition::Secondary, icon);
                }
                e.set_icon_tooltip_text(gtk::EntryIconPosition::Secondary, icon.map(|_| tip));
            }
            Input::Text(_, b) => {
                b.set_opacity(if icon.is_some() { 1.0 } else { 0.0 });
                b.set_sensitive(icon.is_some());
                b.set_icon_name(icon.unwrap_or("edit-clear-symbolic"));
                b.set_tooltip_text(Some(tip));
                // A larger box has no text of its own to stand in for a value
                if message.is_empty() {
                    message = look.placeholder;
                }
            }
        }
        toggle(&self.root, "changed", look.edited);
        toggle(self.widget(), "error", look.wrong);
        toggle(&self.message, "error", look.wrong);
        toggle(&self.message, "dim-label", !look.wrong);
        self.message.set_text(message);
        self.message.set_visible(!message.is_empty());
        self.widget().update_state(&[gtk::accessible::State::Invalid(if look.wrong { gtk::AccessibleInvalidState::True } else { gtk::AccessibleInvalidState::False })]);
        self.widget().update_property(&[gtk::accessible::Property::Description(message)]);
    }
}
pub fn toggle(w: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on { w.add_css_class(class) } else { w.remove_css_class(class) }
}

pub struct Section {
    pub id: &'static str,
    pub root: gtk::Expander,
    pub summary: gtk::Label,
    pub badge: gtk::Label,
    pub save: gtk::Button,
}
pub struct Form {
    pub root: gtk::Box,
    pub fields: Vec<FieldBox>,
    pub sections: Vec<Section>,
    pub map: gtk::Button,
}
pub fn group_icon(id: &str) -> &'static str {
    match id {
        "camera" => "camera-photo-symbolic",
        "lens" => "find-location-symbolic",
        "exposure" => "display-brightness-symbolic",
        "date" => "x-office-calendar-symbolic",
        "place" => "mark-location-symbolic",
        "about" => "document-edit-symbolic",
        _ => "avatar-default-symbolic",
    }
}

impl Form {
    pub fn new() -> Self {
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
        let map = gtk::Button::with_label("Pick on map");
        let mut fields = Vec::new();
        let mut sections = Vec::new();
        for g in &GROUPS {
            let grid = gtk::Grid::builder().row_spacing(8).column_spacing(8).column_homogeneous(true).build();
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
            let save = gtk::Button::builder().label("Save as preset").css_classes(["flat"]).halign(gtk::Align::End).hexpand(true).tooltip_text(format!("Save the {} values as a preset", g.label.to_lowercase())).build();
            let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            if g.id == "place" {
                actions.append(&map);
            }
            actions.append(&save);
            let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_start(4).margin_end(4).margin_bottom(12).build();
            body.append(&grid);
            body.append(&actions);

            let summary = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label"]).build();
            let badge = gtk::Label::builder().valign(gtk::Align::Center).css_classes(["retag-badge"]).visible(false).build();
            let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).build();
            text.append(&gtk::Label::builder().label(g.label).xalign(0.0).css_classes(["heading"]).build());
            text.append(&summary);
            let head = gtk::Box::builder().spacing(10).hexpand(true).margin_start(4).margin_end(4).build();
            head.append(&gtk::Image::from_icon_name(group_icon(g.id)));
            head.append(&text);
            head.append(&badge);
            let section = gtk::Expander::builder().label_widget(&head).child(&body).build();
            section.update_property(&[gtk::accessible::Property::Label(g.label)]);
            root.append(&section);
            sections.push(Section { id: g.id, root: section, summary, badge, save });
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
