//! Picking the place on a map from OpenStreetMap.
use super::dialogs::{Dialog, list};
use super::{App, Say, on};
use crate::fields::{format_gps, parse_gps};
use crate::places::Place;
use gtk::prelude::*;
use gtk::glib;
use serde_json::{Value, json};
use shumate::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub struct MapDialog {
    pub dialog: Dialog,
    app: Rc<App>,
    pub search: gtk::SearchEntry,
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
        let simple = shumate::SimpleMap::builder().map_source(&source).vexpand(true).build();
        let (map, view) = (simple.map()?, simple.viewport()?);
        let pins = shumate::MarkerLayer::new(&view);
        simple.add_overlay_layer(&pins);
        // Markers are centred on their spot, so the room below lets the tip of the pin point at it
        let icon = gtk::Image::builder().icon_name("mark-location-symbolic").css_classes(["retag-pin"]).margin_bottom(36).build();
        let pin = shumate::Marker::builder().child(&icon).visible(false).build();
        pins.add_marker(&pin);

        let dialog = Dialog::new(app, "Where were these taken?", Some("Use this spot"), (820, 640));
        let search = gtk::SearchEntry::builder().placeholder_text("Search for a place, then press Enter").build();
        let (found, results) = list();
        found.set_selection_mode(gtk::SelectionMode::Browse);
        results.set_vexpand(false);
        results.set_propagate_natural_height(true);
        results.set_max_content_height(190);
        results.set_visible(false);
        let status = gtk::Label::builder().xalign(0.0).wrap(true).css_classes(["dim-label"]).build();
        let names = gtk::CheckButton::builder().label("Fill in city, region and country too").active(true).build();
        dialog.body.append(&search);
        dialog.body.append(&results);
        dialog.body.append(&gtk::Frame::builder().child(&simple).build());
        dialog.body.append(&status);
        dialog.body.append(&names);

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
        click.connect_released(on!(me, |_, _, x, y| {
            // Dragging the map around is not choosing a spot
            if (x - from.get().0).hypot(y - from.get().1) < 6.0 {
                me.set_spot(Some(me.view.widget_coords_to_location(&me.map, x, y)));
            }
        }));
        me.map.add_controller(click);
        me.search.connect_activate(on!(me, |_| { glib::spawn_future_local(on!(me => me, async move { me.look_up().await })); }));
        me.dialog.ok.connect_clicked(on!(me, |_| { glib::spawn_future_local(on!(me => me, async move { me.use_spot().await })); }));
        me.dialog.window.present();
        me.search.grab_focus();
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
            let b = gtk::Button::builder().css_classes(["flat"]).child(&gtk::Label::builder().label(&p.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build()).build();
            b.connect_clicked(on!(self => me, p, |_| me.choose(&p)));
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
        if self.dialog.window.is_visible() {
            self.app.fill(values);
            self.dialog.window.close();
        }
    }
}
