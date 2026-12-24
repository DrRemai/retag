//! Saving and editing presets, and copying values from another photo.
use super::{App, Say, describe, form::group_icon, on, plural};
use crate::fields::{FIELDS, GROUPS, Values, field, group_label, normalize, shown};
use crate::store::Preset;
use futures_channel::oneshot;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// A window over the main one, with Cancel and one thing to do. Without a name for that, there is only a way to close it.
pub struct Dialog {
    pub window: gtk::Window,
    pub body: gtk::Box,
    pub ok: gtk::Button,
}
impl Dialog {
    pub fn new(app: &App, title: &str, ok: Option<&str>, (width, height): (i32, i32)) -> Self {
        let window = gtk::Window::builder().transient_for(&app.window).modal(true).title(title).default_width(width).default_height(height).build();
        let bar = gtk::HeaderBar::new();
        let button = gtk::Button::builder().label(ok.unwrap_or("")).css_classes(["suggested-action"]).build();
        if ok.is_some() {
            let cancel = gtk::Button::with_label("Cancel");
            cancel.connect_clicked(glib::clone!(#[weak] window, move |_| window.close()));
            bar.set_show_title_buttons(false);
            bar.pack_start(&cancel);
            bar.pack_end(&button);
        }
        window.set_titlebar(Some(&bar));
        let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_top(12).margin_bottom(12).margin_start(12).margin_end(12).build();
        window.set_child(Some(&body));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(#[weak] window, #[upgrade_or] glib::Propagation::Proceed, move |_, key, _, _| {
            if key == gdk::Key::Escape {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }));
        window.add_controller(keys);
        Self { window, body, ok: button }
    }
}
pub fn help(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).wrap(true).css_classes(["dim-label"]).build()
}
pub fn list() -> (gtk::ListBox, gtk::ScrolledWindow) {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    let scroll = gtk::ScrolledWindow::builder().child(&list).has_frame(true).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    (list, scroll)
}
pub fn row(inside: &impl IsA<gtk::Widget>) -> gtk::ListBoxRow {
    gtk::ListBoxRow::builder().child(inside).activatable(false).focusable(false).build()
}

/// A list of values to tick, for "Save as preset" and "Copy from a photo" alike
pub struct Chooser {
    pub dialog: Dialog,
    pub name: gtk::Entry,
    pub group: gtk::DropDown,
    pub ticks: Vec<(&'static str, gtk::CheckButton)>,
}
pub struct Chosen {
    pub name: String,
    pub group: String,
    pub fields: Values,
}
impl Chooser {
    /// `preset` holds the suggested name and group
    fn open(app: &App, title: &str, hint: &str, ok: &str, values: Values, checked: impl Fn(&str) -> bool, preset: Option<(&str, &str)>) -> (Rc<Self>, oneshot::Receiver<Option<Chosen>>) {
        let dialog = Dialog::new(app, title, Some(ok), (460, 480));
        let name = gtk::Entry::builder().hexpand(true).placeholder_text("Name").activates_default(true).build();
        name.update_property(&[gtk::accessible::Property::Label("Name")]);
        let group = gtk::DropDown::from_strings(&GROUPS.each_ref().map(|g| g.label));
        group.set_tooltip_text(Some("Where the preset belongs"));
        if let Some((guess, id)) = preset {
            name.set_text(guess);
            group.set_selected(GROUPS.iter().position(|g| g.id == id).unwrap_or(0) as u32);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&name);
            line.append(&group);
            dialog.body.append(&line);
        }
        dialog.body.append(&help(hint));
        let (rows, scroll) = list();
        let mut ticks = Vec::new();
        for x in FIELDS.iter().filter(|x| values.contains_key(x.key)) {
            let text = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            text.append(&gtk::Label::builder().label(x.label).xalign(0.0).width_chars(15).build());
            let value = shown(x.key, &values[x.key]).replace('\n', " ");
            text.append(&gtk::Label::builder().label(&value).tooltip_text(&value).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label"]).build());
            let tick = gtk::CheckButton::builder().child(&text).active(checked(x.key)).margin_start(8).margin_end(8).margin_top(4).margin_bottom(4).build();
            tick.update_property(&[gtk::accessible::Property::Label(&format!("{}: {value}", x.label))]);
            rows.append(&row(&tick));
            ticks.push((x.key, tick));
        }
        dialog.body.append(&scroll);
        dialog.window.set_default_widget(Some(&dialog.ok));
        let c = Rc::new(Self { dialog, name, group, ticks });

        let needs_name = preset.is_some();
        let refresh = glib::clone!(#[weak] c, move || {
            c.dialog.ok.set_sensitive(c.ticks.iter().any(|(_, t)| t.is_active()) && (!needs_name || !c.name.text().trim().is_empty()));
        });
        for (_, t) in &c.ticks {
            t.connect_toggled(glib::clone!(#[strong] refresh, move |_| refresh()));
        }
        c.name.connect_changed(glib::clone!(#[strong] refresh, move |_| refresh()));
        refresh();

        let (tx, rx) = oneshot::channel();
        let tx = Rc::new(RefCell::new(Some(tx)));
        let answer = Rc::new(move |chosen: Option<Chosen>| if let Some(tx) = tx.take() { let _ = tx.send(chosen); });
        c.dialog.ok.connect_clicked(glib::clone!(#[weak] c, #[strong] answer, move |_| {
            let picked = c.ticks.iter().filter(|(_, t)| t.is_active()).map(|(k, _)| (*k, values[k].clone())).collect();
            answer(Some(Chosen { name: c.name.text().trim().into(), group: GROUPS[c.group.selected() as usize].id.into(), fields: picked }));
            c.dialog.window.close();
        }));
        // Holds on to the dialog until it is closed
        let keep = RefCell::new(Some(c.clone()));
        c.dialog.window.connect_close_request(move |_| {
            answer(None);
            keep.take();
            glib::Propagation::Proceed
        });
        c.dialog.window.present();
        (c, rx)
    }
}

impl App {
    /// What a preset could be made of right now: pending changes first, then what the selected photos share
    fn current_values(&self) -> Values {
        FIELDS.iter().filter(|x| x.key != "shift").filter_map(|x| {
            let edit = self.edits.borrow().get(x.key).cloned();
            let v = match edit { Some(e) => normalize(x.key, &e).ok()?, None => self.shared(x.key).value };
            (!v.is_empty()).then_some((x.key, v))
        }).collect()
    }
    pub async fn save_preset(self: Rc<Self>, group: &'static str) {
        if let Some((_, answer)) = self.preset_dialog(group) && let Ok(Some(c)) = answer.await {
            self.store_preset(c);
        }
    }
    pub fn preset_dialog(&self, group: &'static str) -> Option<(Rc<Chooser>, oneshot::Receiver<Option<Chosen>>)> {
        let values = self.current_values();
        let in_group = |k: &str| field(k).is_some_and(|x| x.group == group);
        if !values.keys().any(|k| in_group(k)) {
            self.say(&format!("Fill in something under {} first, or select a photo that has it", group_label(group)), Say::Bad);
            return None;
        }
        let guess = match group {
            "camera" => values.get("model"),
            "lens" => values.get("lensModel"),
            "place" => values.get("sublocation").or(values.get("city")),
            "credit" => values.get("artist"),
            _ => None,
        }.cloned().unwrap_or_default();
        Some(Chooser::open(self, "Save as preset", "Tick what this preset should fill in.", "Save preset", values, in_group, Some((&guess, group))))
    }
    pub fn store_preset(self: &Rc<Self>, c: Chosen) {
        let fields = c.fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        let mut presets = self.presets.borrow_mut();
        let known = presets.iter_mut().find(|p| p.group == c.group && p.name.to_lowercase() == c.name.to_lowercase());
        let verb = if let Some(p) = known {
            (p.name, p.fields) = (c.name.clone(), fields);
            "Updated"
        } else {
            presets.push(Preset { id: glib::uuid_string_random().into(), name: c.name.clone(), group: c.group, fields });
            "Saved"
        };
        drop(presets);
        self.say(&format!("{verb} the preset “{}”", c.name), Say::Info);
        self.keep_presets();
    }

    pub(super) async fn pick_source(self: Rc<Self>) {
        let d = gtk::FileDialog::builder().title("Copy values from which photo?").accept_label("Choose").build();
        if let Some(p) = self.setting("fillFolder") {
            d.set_initial_folder(Some(&gio::File::for_path(p)));
        }
        let Some(path) = d.open_future(Some(&self.window)).await.ok().and_then(|x| x.path()) else { return };
        if let Some(folder) = path.parent() {
            self.remember("fillFolder", json!(folder.to_string_lossy()));
        }
        if let Some((_, answer)) = self.copy_dialog(path).await && let Ok(Some(c)) = answer.await {
            self.fill(c.fields);
        }
    }
    pub async fn copy_dialog(&self, path: PathBuf) -> Option<(Rc<Chooser>, oneshot::Receiver<Option<Chosen>>)> {
        let engine = self.engine.clone();
        let photo = gio::spawn_blocking(move || engine.read(&path)).await.ok()?;
        let name = photo.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(e) = photo.error {
            self.say(&format!("{name}: {e}"), Say::Bad);
            return None;
        }
        if photo.values.is_empty() {
            self.say(&format!("{name} has no metadata to copy"), Say::Bad);
            return None;
        }
        // A phone picture is usually wanted for its place, a RAW for everything
        let raw = photo.raw;
        let wanted = move |k: &str| raw || field(k).is_some_and(|x| x.group == "place");
        Some(Chooser::open(self, &format!("Copy from {name}"), "Tick what to take over. Nothing is written until you choose Write.", "Fill in", photo.values, wanted, None))
    }
}

pub struct Manager {
    pub dialog: Dialog,
    list: gtk::ListBox,
}
impl Manager {
    pub fn open(app: &Rc<App>) -> Rc<Self> {
        let dialog = Dialog::new(app, "Edit presets", None, (520, 420));
        dialog.body.append(&help("Change a name by typing over it. To change the values, save the preset again under the same name."));
        let (list, scroll) = list();
        list.set_placeholder(Some(&gtk::Label::builder().label("No presets yet.").margin_top(24).margin_bottom(24).build()));
        dialog.body.append(&scroll);
        let m = Rc::new(Self { dialog, list });
        m.fill(app);
        m.dialog.window.present();
        m
    }
    fn fill(self: &Rc<Self>, app: &Rc<App>) {
        self.list.remove_all();
        for p in app.presets.borrow().iter() {
            let line = gtk::Box::builder().spacing(8).margin_top(6).margin_bottom(6).margin_start(8).margin_end(8).build();
            let name = gtk::Entry::builder().text(&p.name).width_chars(18).build();
            name.update_property(&[gtk::accessible::Property::Label("Preset name")]);
            let what = p.fields.values().filter(|v| !v.is_empty()).cloned().collect::<Vec<_>>().join(", ").replace('\n', " ");
            let what = if what.is_empty() { format!("Removes {}", plural(p.fields.len(), "value")) } else { what };
            let delete = gtk::Button::builder().label("Delete").css_classes(["flat"]).build();
            line.append(&gtk::Image::from_icon_name(group_icon(&p.group)));
            line.append(&name);
            line.append(&gtk::Label::builder().label(what).tooltip_text(describe(p)).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label"]).build());
            line.append(&delete);
            self.list.append(&row(&line));

            let id = p.id.clone();
            let owner = app.clone();
            let rename = move |e: &gtk::Entry| {
                let text = e.text().trim().to_string();
                let old = owner.presets.borrow().iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
                if text.is_empty() {
                    e.set_text(&old);
                } else if text != old {
                    owner.presets.borrow_mut().iter_mut().filter(|p| p.id == id).for_each(|p| p.name = text.clone());
                    owner.keep_presets();
                }
            };
            name.connect_activate(rename.clone());
            let focus = gtk::EventControllerFocus::new();
            focus.connect_leave(glib::clone!(#[weak] name, move |_| rename(&name)));
            name.add_controller(focus);

            let id = p.id.clone();
            let m = Rc::downgrade(self);
            delete.connect_clicked(on!(app, |b| {
                if b.label().as_deref() == Some("Delete") {
                    b.set_label("Really delete?");
                    b.add_css_class("destructive-action");
                    return;
                }
                app.presets.borrow_mut().retain(|p| p.id != id);
                app.keep_presets();
                if let Some(m) = m.upgrade() {
                    m.fill(app);
                }
            }));
            let focus = gtk::EventControllerFocus::new();
            focus.connect_leave(glib::clone!(#[weak] delete, move |_| {
                delete.set_label("Delete");
                delete.remove_css_class("destructive-action");
            }));
            delete.add_controller(focus);
        }
    }
}
