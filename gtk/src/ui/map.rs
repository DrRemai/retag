//! Picking the place on a map from OpenStreetMap.
use super::dialogs::{Dialog, help, list};
use super::widgets::{as_high, button, icon, icon_button};
use super::{App, Say};
use crate::fields::{format_gps, parse_gps};
use crate::places::Place;
use gtk::prelude::*;
use gtk::glib;
use serde_json::{Value, json};
use shumate::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct MapDialog {
    pub dialog: Rc<Dialog>,
    app: Rc<App>,
    pub search: gtk::Entry,
    results: gtk::ScrolledWindow,
    pub found: gtk::ListBox,
    pub status: gtk::Label,
    names: gtk::CheckButton,
    pub map: shumate::Map,
    view: shumate::Viewport,
    pin: shumate::Marker,
    pub spot: Cell<Option<(f64, f64)>>,
}
impl MapDialog {
    pub fn open(app: &Rc<App>) -> Option<Rc<Self>> {
        let source = shumate::MapSourceRegistry::with_defaults().by_id(shumate::MAP_SOURCE_OSM_MAPNIK)?;
        let height = (f64::from(app.window.height()) * 0.46).min(430.0) as i32;
        let simple = shumate::SimpleMap::builder().map_source(&source).show_zoom_buttons(false).height_request(120).hexpand(true).build();
        for extra in [simple.compass().map(|w| w.upcast::<gtk::Widget>()), simple.scale().map(|w| w.upcast()), simple.license().map(|w| w.upcast())].into_iter().flatten() {
            extra.set_visible(false);
        }
        let (map, view) = (simple.map()?, simple.viewport()?);
        let pins = shumate::MarkerLayer::new(&view);
        simple.add_overlay_layer(&pins);
        let pin = shumate::Marker::builder().child(&gtk::Box::builder().css_classes(["pin"]).build()).visible(false).can_target(false).build();
        pins.add_marker(&pin);

        let dialog = Dialog::new(app, "Where were these taken?", Some("Use this spot"), 840);
        let search = gtk::Entry::builder().placeholder_text("Search for a place").hexpand(true).valign(gtk::Align::Center).build();
        search.update_property(&[gtk::accessible::Property::Label("Search for a place")]);
        let clear = icon_button("close", "Clear");
        clear.set_visible(false);
        let find = button("tonal", None, "Search");
        let line = gtk::Box::builder().spacing(12).css_classes(["search"]).build();
        for w in [icon("search").upcast_ref::<gtk::Widget>(), search.upcast_ref(), clear.upcast_ref(), find.upcast_ref()] {
            line.append(w);
        }
        search.connect_changed(glib::clone!(#[weak] clear, move |e| clear.set_visible(!e.text().is_empty())));
        clear.connect_clicked(glib::clone!(#[weak] search, move |_| { search.set_text(""); search.grab_focus(); }));
        find.connect_clicked(glib::clone!(#[weak] search, move |_| search.emit_activate()));
        let (found, results) = list(app, 0.22);
        results.add_css_class("results");
        results.set_visible(false);
        let status = help("");
        let names = gtk::CheckButton::builder().label("Fill in city, region and country too").active(true).build();

        let zoom = gtk::Box::builder().orientation(gtk::Orientation::Vertical).halign(gtk::Align::Start).valign(gtk::Align::Start).css_classes(["map-zoom"]).build();
        for (sign, text, by) in [("+", "Zoom in", 1.0), ("−", "Zoom out", -1.0)] {
            let b = gtk::Button::builder().label(sign).tooltip_text(text).build();
            b.update_property(&[gtk::accessible::Property::Label(text)]);
            b.connect_clicked(glib::clone!(#[weak] view, move |_| view.set_zoom_level((view.zoom_level() + by).round().clamp(1.0, 19.0))));
            zoom.append(&b);
        }
        let around = gtk::Overlay::builder().child(&simple).overflow(gtk::Overflow::Hidden).css_classes(["map"]).build();
        around.add_overlay(&zoom);
        around.add_overlay(&gtk::Label::builder().label("© OpenStreetMap contributors").halign(gtk::Align::End).valign(gtk::Align::End).css_classes(["map-license"]).build());
        dialog.add(&line);
        dialog.add(&results);
        dialog.add(&as_high(&around, height));
        dialog.add(&status);
        dialog.actions.prepend(&names);

        let me = Rc::new(Self { dialog, app: app.clone(), search, results, found, status, names, map, view, pin, spot: Cell::default() });
        let start = parse_gps(app.edits.borrow().get("gps").unwrap_or(&app.shared("gps").value));
        me.set_spot(start);
        let last = app.settings.borrow().get("mapView").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>());
        let (lat, lng, zoom) = match (start, last.as_deref()) {
            (Some((lat, lng)), _) => (lat, lng, 14.0),
            (None, Some([lat, lng, zoom])) => (*lat, *lng, *zoom),
            _ => (30.0, 10.0, 2.0),
        };
        me.go_to(lat, lng, zoom);

        let click = gtk::GestureClick::new();
        let from = Rc::new(Cell::new((0.0, 0.0)));
        click.connect_pressed(glib::clone!(#[strong] from, move |_, _, x, y| from.set((x, y))));
        click.connect_released(glib::clone!(#[weak] me, move |_, _, x, y| {
            // Dragging the map around is not choosing a spot
            if (x - from.get().0).hypot(y - from.get().1) < 6.0 {
                me.set_spot(Some(me.view.widget_coords_to_location(&me.map, x, y)));
            }
        }));
        me.map.add_controller(click);
        me.search.connect_activate(glib::clone!(#[weak] me, move |_| { glib::spawn_future_local(async move { me.look_up().await }); }));
        me.dialog.ok.connect_clicked(glib::clone!(#[weak] me, move |_| { glib::spawn_future_local(async move { me.use_spot().await }); }));
        let keep = me.clone();
        me.dialog.open(Some(me.search.upcast_ref()), move || drop(keep));
        Some(me)
    }
    fn go_to(&self, lat: f64, lng: f64, zoom: f64) {
        self.view.set_zoom_level(zoom.clamp(1.0, 19.0));
        self.view.set_location(lat, lng);
    }
    pub fn set_spot(&self, spot: Option<(f64, f64)>) {
        self.spot.set(spot);
        self.pin.set_visible(spot.is_some());
        self.dialog.ok.set_sensitive(spot.is_some());
        match spot {
            Some((lat, lng)) => {
                self.pin.set_location(lat, lng);
                self.status.set_text(&format_gps(lat, lng));
            }
            None => self.status.set_text("Click the map to set the spot."),
        }
    }
    async fn look_up(self: Rc<Self>) {
        let words = self.search.text().trim().to_string();
        if words.is_empty() {
            return;
        }
        self.status.set_text("Searching");
        let Ok(places) = self.app.places.find(&words).await else {
            return self.status.set_text("The search did not answer. Check the internet connection, or click the map instead.");
        };
        self.status.set_text(&if places.is_empty() { format!("Nothing found for “{words}”.") } else { "Choose a result, then click the map to fine-tune.".into() });
        self.found.remove_all();
        self.results.set_visible(!places.is_empty());
        for p in places {
            let b = gtk::Button::builder().child(&gtk::Label::builder().label(&p.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build()).build();
            b.connect_clicked(glib::clone!(#[weak(rename_to = me)] self, move |_| me.choose(&p)));
            self.found.append(&super::dialogs::row(&b));
        }
    }
    fn choose(&self, p: &Place) {
        self.results.set_visible(false);
        // Close enough to fill the view with the place, however large it is
        let zoom = p.area.map_or(14.0, |[south, north, west, east]| {
            let span = ((east - west).abs() / 360.0 * 256.0 / f64::from(self.map.width().max(200))).max((north - south).abs() / 170.0 * 256.0 / f64::from(self.map.height().max(200)));
            (-span.max(1e-9).log2()).floor().clamp(2.0, 16.0)
        });
        self.go_to(p.lat, p.lng, zoom);
        self.set_spot(Some((p.lat, p.lng)));
    }
    async fn use_spot(self: Rc<Self>) {
        let Some((lat, lng)) = self.spot.get() else { return };
        self.app.remember("mapView", json!([self.view.latitude(), self.view.longitude(), self.view.zoom_level()]));
        let mut values = vec![("gps", format_gps(lat, lng))];
        if self.names.is_active() {
            self.dialog.ok.set_sensitive(false);
            self.status.set_text("Looking up the place name");
            match self.app.places.at(lat, lng).await {
                Ok(a) => {
                    for (k, v) in [("city", a.city), ("state", a.state), ("country", a.country)] {
                        self.app.edits.borrow_mut().remove(k);
                        if !v.is_empty() {
                            values.push((k, v));
                        }
                    }
                }
                Err(_) => self.app.say("Set the coordinates, but could not look up the place name", Say::Bad),
            }
        }
        // Closed while the name was being looked up means the person changed their mind
        if self.dialog.is_open() {
            self.app.fill(values);
            self.dialog.close();
        }
    }
}
