//! Finds the RAW behind each export and copies its values back.
use super::dialogs::{Dialog, help, list, row};
use super::{App, on, plural};
use crate::engine::{Match, Mode, RAW};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub struct RestoreDialog {
    pub dialog: Dialog,
    app: Rc<App>,
    photos: Vec<PathBuf>,
    pub folder: gtk::Label,
    list: gtk::ListBox,
    pub matches: RefCell<Vec<Match>>,
    pub replace: gtk::CheckButton,
    search: Cell<u32>,
}
impl RestoreDialog {
    pub fn open(app: &Rc<App>) -> Rc<Self> {
        let dialog = Dialog::new(app, "Restore from RAW", Some("Restore"), (680, 560));
        dialog.body.append(&help("Finds the RAW each export came from by its file name, so DSC01234_16x9.jpg belongs to DSC01234.ARW, and copies camera, lens, exposure and date back. RAW files are only read."));
        let choose = gtk::Button::with_label("Choose RAW folder…");
        let folder = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::Middle).css_classes(["dim-label"]).build();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.append(&choose);
        line.append(&folder);
        dialog.body.append(&line);
        let (list, scroll) = list();
        dialog.body.append(&scroll);
        let missing = gtk::CheckButton::builder().label("Only what is missing from the export").active(true).build();
        let replace = gtk::CheckButton::builder().label("Everything the RAW has, replacing what is there").group(&missing).build();
        dialog.body.append(&missing);
        dialog.body.append(&replace);
        dialog.ok.set_sensitive(false);

        let photos = app.targets().iter().map(|t| t.photo().path.clone()).collect();
        let me = Rc::new(Self { dialog, app: app.clone(), photos, folder, list, matches: RefCell::default(), replace, search: Cell::default() });
        choose.connect_clicked(on!(me, |_| { glib::spawn_future_local(on!(me => me, async move {
            if let Some(f) = me.app.pick_folder(&me.dialog.window, "Where are the RAW files?", "rawFolder").await {
                me.look_in(f).await;
            }
        })); }));
        me.dialog.ok.connect_clicked(on!(me, |_| me.go()));
        me.dialog.window.present();
        if let Some(f) = app.setting("rawFolder") {
            glib::spawn_future_local(on!(me => me, async move { me.look_in(f).await }));
        }
        me
    }

    pub async fn look_in(self: Rc<Self>, folder: PathBuf) {
        let mine = self.search.get() + 1;
        self.search.set(mine);
        self.folder.set_text(&format!("Looking through {}", folder.display()));
        self.dialog.ok.set_sensitive(false);
        let (engine, photos, inside) = (self.app.engine.clone(), self.photos.clone(), folder.clone());
        let found = gio::spawn_blocking(move || engine.match_raws(&photos, &inside)).await.unwrap_or_default();
        if self.search.get() != mine {
            return; // another folder was chosen meanwhile
        }
        self.folder.set_text(&folder.to_string_lossy());
        self.folder.set_tooltip_text(Some(&folder.to_string_lossy()));
        self.matches.replace(found);
        self.fill(&folder);
    }

    fn fill(self: &Rc<Self>, folder: &Path) {
        self.list.remove_all();
        let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for (i, m) in self.matches.borrow().iter().enumerate() {
            let line = gtk::Box::builder().spacing(12).homogeneous(false).margin_top(4).margin_bottom(4).margin_start(8).margin_end(8).build();
            line.append(&gtk::Label::builder().label(name(&m.path)).tooltip_text(m.path.to_string_lossy()).xalign(0.0).hexpand(true).width_chars(16).max_width_chars(1).ellipsize(gtk::pango::EllipsizeMode::Middle).build());
            if m.candidates.len() > 1 {
                // RAWs that share a name differ by folder, so only the part below the chosen folder is shown
                let mut names = vec![format!("{} share this name. Choose one", plural(m.candidates.len(), "RAW"))];
                names.extend(m.candidates.iter().map(|c| c.strip_prefix(folder).unwrap_or(c).to_string_lossy().into_owned()));
                let pick = gtk::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
                pick.set_hexpand(true);
                pick.set_size_request(220, -1);
                pick.set_selected(m.choice.as_ref().and_then(|c| m.candidates.iter().position(|x| x == c)).map_or(0, |n| n as u32 + 1));
                pick.connect_selected_notify(on!(self => self_, i, |d| {
                    let mut all = self_.matches.borrow_mut();
                    all[i].choice = (d.selected() as usize).checked_sub(1).and_then(|n| all[i].candidates.get(n).cloned());
                    drop(all);
                    self_.count();
                }));
                line.append(&pick);
            } else {
                let text = m.choice.as_deref().map_or("No RAW with a matching name".into(), name);
                let l = gtk::Label::builder().label(text).xalign(0.0).hexpand(true).width_chars(16).max_width_chars(1).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
                match &m.choice {
                    Some(c) => l.set_tooltip_text(Some(&c.to_string_lossy())),
                    None => l.add_css_class("dim-label"),
                }
                line.append(&l);
            }
            let other = gtk::Button::builder().label("Choose file…").css_classes(["flat"]).build();
            let folder = folder.to_path_buf();
            other.connect_clicked(on!(self => self_, i, |_| {
                let folder = folder.clone();
                glib::spawn_future_local(on!(self_ => me, async move { me.pick(i, &folder).await }));
            }));
            line.append(&other);
            self.list.append(&row(&line));
        }
        self.count();
    }

    async fn pick(self: Rc<Self>, i: usize, folder: &Path) {
        let kinds = gtk::FileFilter::new();
        kinds.set_name(Some("RAW photos"));
        for x in RAW {
            kinds.add_suffix(x);
        }
        let d = gtk::FileDialog::builder().title("Choose the RAW").filters(&gio::ListStore::from_iter([kinds])).initial_folder(&gio::File::for_path(folder)).build();
        if let Some(raw) = d.open_future(Some(&self.dialog.window)).await.ok().and_then(|f| f.path()) {
            if let Some(m) = self.matches.borrow_mut().get_mut(i) {
                (m.candidates, m.choice) = (vec![raw.clone()], Some(raw));
            }
            self.fill(folder);
        }
    }

    fn count(&self) {
        let n = self.matches.borrow().iter().filter(|m| m.choice.is_some()).count();
        self.dialog.ok.set_sensitive(n > 0);
        self.dialog.ok.set_label(&if n > 0 { format!("Restore {}", plural(n, "photo")) } else { "Restore".into() });
    }
    fn go(&self) {
        let pairs: Vec<(PathBuf, PathBuf)> = self.matches.borrow().iter().filter_map(|m| Some((m.path.clone(), m.choice.clone()?))).collect();
        let mode = if self.replace.is_active() { Mode::Replace } else { Mode::Missing };
        let app = self.app.clone();
        self.dialog.window.close();
        glib::spawn_future_local(async move { app.work(pairs.len(), "Restored", move |e| e.restore(&pairs, mode)).await });
    }
}
