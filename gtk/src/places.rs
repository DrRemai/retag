//! Place search. Only the words or coordinates looked up are sent, never anything about the photos.
use gtk::glib;
use serde_json::Value;
use soup::prelude::*;
use std::cell::Cell;
use std::time::{Duration, Instant};

pub const AGENT: &str = concat!("Retag/", env!("CARGO_PKG_VERSION"), " (personal desktop photo metadata tool)");

#[derive(Clone, Debug, Default)]
pub struct Address {
    pub city: String,
    pub state: String,
    pub country: String,
}
#[derive(Clone, Debug)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lng: f64,
    /// South, north, west, east
    pub area: Option<[f64; 4]>,
}

pub struct Places {
    session: soup::Session,
    next: Cell<Instant>,
}
impl Default for Places {
    fn default() -> Self {
        let session = soup::Session::builder().user_agent(AGENT).timeout(12).build();
        Self { session, next: Cell::new(Instant::now()) }
    }
}
impl Places {
    async fn ask(&self, route: &str, query: &str) -> Result<Value, String> {
        // Their limit is one request per second
        let wait = self.next.get().saturating_duration_since(Instant::now());
        self.next.set(Instant::now() + wait + Duration::from_millis(1100));
        glib::timeout_future(wait).await;
        let url = format!("https://nominatim.openstreetmap.org/{route}?format=jsonv2&addressdetails=1&{query}");
        let message = soup::Message::new("GET", &url).map_err(|e| e.to_string())?;
        if let Some(headers) = message.request_headers() {
            let languages: Vec<_> = glib::language_names().iter().map(|l| l.split(['.', '@']).next().unwrap_or("").replace('_', "-")).filter(|l| !l.is_empty() && l != "C" && l != "POSIX").collect();
            headers.append("Accept-Language", if languages.is_empty() { "en".into() } else { languages.join(", ") }.as_str());
        }
        let body = self.session.send_and_read_future(&message, glib::Priority::DEFAULT).await.map_err(|e| e.to_string())?;
        if message.status() != soup::Status::Ok {
            return Err(format!("OpenStreetMap answered with {:?}", message.status()));
        }
        serde_json::from_slice(&body).map_err(|e| e.to_string())
    }

    pub async fn find(&self, words: &str) -> Result<Vec<Place>, String> {
        let q = glib::Uri::escape_string(words, None, false);
        let found = self.ask("search", &format!("limit=6&q={q}")).await?;
        let number = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
        Ok(found.as_array().into_iter().flatten().filter_map(|r| {
            let area = r["boundingbox"].as_array().and_then(|b| b.iter().map(number).collect::<Option<Vec<f64>>>()?.try_into().ok());
            Some(Place { name: r["display_name"].as_str()?.into(), lat: number(&r["lat"])?, lng: number(&r["lon"])?, area })
        }).collect())
    }

    pub async fn at(&self, lat: f64, lng: f64) -> Result<Address, String> {
        let found = self.ask("reverse", &format!("zoom=14&lat={lat}&lon={lng}")).await?;
        let first = |keys: &[&str]| keys.iter().find_map(|k| found["address"][k].as_str()).unwrap_or("").to_string();
        Ok(Address { city: first(&["city", "town", "village", "municipality"]), state: first(&["state"]), country: first(&["country"]) })
    }
}
