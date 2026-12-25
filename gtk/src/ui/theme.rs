//! The look: colours, font and icons, light or dark.
use super::APP_ID;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

/// Setting, icon and description
pub const THEMES: [(&str, &str, &str); 3] = [("system", "routine", "Light or dark: same as the system"), ("light", "light-mode", "Light"), ("dark", "dark-mode", "Dark")];
/// Above `~/.config/gtk-4.0/gtk.css`, which often holds a whole theme that would tear this look apart
const LOOK: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 1;

pub struct Theme {
    colours: gtk::CssProvider,
    choice: Cell<usize>,
    window: gtk::ApplicationWindow,
}
impl Theme {
    /// Before the first widget is made
    pub fn prepare() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            add_fonts();
            let icons = glib::Bytes::from_static(include_bytes!(concat!(env!("OUT_DIR"), "/retag.gresource")));
            gio::resources_register(&gio::Resource::from_data(&icons).expect("packed while building"));
            gtk::Window::set_default_icon_name(APP_ID);
            if let Some(system) = gtk::Settings::default() {
                // Hinting pulls letters of this font beyond the room GTK leaves for them, which cuts off their edges
                system.set_gtk_xft_hinting(0);
                system.set_property("gtk-hint-font-metrics", false);
                if let Some(mode) = system.find_property("gtk-font-rendering") {
                    system.set_property_from_value("gtk-font-rendering", &glib::EnumClass::with_type(mode.value_type()).and_then(|c| c.to_value_by_nick("manual")).expect("known since GTK 4.16"));
                }
            }
            if let Some(display) = gdk::Display::default() {
                gtk::IconTheme::for_display(&display).add_resource_path("/io/github/drremai/Retag/icons");
            }
        });
    }
    pub fn new(window: &gtk::ApplicationWindow, choice: Option<&str>) -> Rc<Self> {
        let display = WidgetExt::display(window);
        let colours = gtk::CssProvider::new();
        // Low enough for colours of the same names in any other place to win
        gtk::style_context_add_provider_for_display(&display, &colours, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        let style = gtk::CssProvider::new();
        style.load_from_string(include_str!("style.css"));
        gtk::style_context_add_provider_for_display(&display, &style, LOOK);

        // The person's own rules, taken up as soon as the file is saved
        let own = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(&display, &own, LOOK + 1);
        let folder = glib::user_config_dir().join("retag");
        if cfg!(windows) {
            // Where changes can only be noticed in a folder that exists
            let _ = fs::create_dir_all(&folder);
        }
        let file = gio::File::for_path(folder.join("style.css"));
        let load = glib::clone!(#[strong] own, #[strong] file, move || own.load_from_string(&file.path().and_then(|p| fs::read_to_string(p).ok()).unwrap_or_default()));
        load();
        if let Ok(watch) = file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
            // The closure holds on to the monitor itself, which would stop otherwise
            let keep = watch.clone();
            watch.connect_changed(move |_, _, _, _| { let _ = &keep; load() });
        }

        let me = Rc::new(Self { colours, choice: Cell::new(THEMES.iter().position(|t| Some(t.0) == choice).unwrap_or(0)), window: window.clone() });
        let settings = WidgetExt::settings(window);
        for name in ["gtk-interface-color-scheme", "gtk-theme-name", "gtk-application-prefer-dark-theme"] {
            if settings.find_property(name).is_some() {
                settings.connect_notify_local(Some(name), glib::clone!(#[weak] me, move |_, _| me.show()));
            }
        }
        if cfg!(windows) {
            // GTK does not pass on the choice made in the settings of Windows, so it is looked up whenever the window comes to the front
            window.connect_is_active_notify(glib::clone!(#[weak] me, move |_| me.show()));
        }
        me.show();
        me
    }
    pub fn choice(&self) -> &'static (&'static str, &'static str, &'static str) {
        &THEMES[self.choice.get()]
    }
    pub fn next(&self) {
        self.choice.set((self.choice.get() + 1) % THEMES.len());
        self.show();
    }
    pub fn is_dark(&self) -> bool {
        match self.choice().0 {
            "system" => system_is_dark(&WidgetExt::settings(&self.window)),
            other => other == "dark",
        }
    }
    fn show(&self) {
        let dark = self.is_dark();
        self.colours.load_from_string(if dark { include_str!("dark.css") } else { include_str!("light.css") });
        super::toggle(&self.window, "dark", dark);
    }
}

#[cfg(windows)]
fn system_is_dark(_: &gtk::Settings) -> bool {
    use std::ffi::{CStr, c_char, c_void};
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueA(key: *mut c_void, path: *const c_char, name: *const c_char, flags: u32, kind: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
    }
    const PATH: &CStr = c"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    const CURRENT_USER: usize = 0x8000_0001u32 as i32 as usize;
    const ONLY_NUMBERS: u32 = 0x10;
    let (mut light, mut size) = (1u32, 4u32);
    let found = unsafe { RegGetValueA(CURRENT_USER as *mut c_void, PATH.as_ptr(), c"AppsUseLightTheme".as_ptr(), ONLY_NUMBERS, std::ptr::null_mut(), (&raw mut light).cast(), &raw mut size) };
    found == 0 && light == 0
}
#[cfg(not(windows))]
fn system_is_dark(settings: &gtk::Settings) -> bool {
    // GTK knows what the desktop prefers since 4.20. Before that, dark desktops choose a dark theme.
    if settings.find_property("gtk-interface-color-scheme").is_some() {
        let scheme = settings.property_value("gtk-interface-color-scheme");
        match glib::EnumValue::from_value(&scheme).map(|(_, v)| v.nick().to_string()).as_deref() {
            Some("dark") => return true,
            Some("light") => return false,
            _ => {}
        }
    }
    settings.property::<bool>("gtk-application-prefer-dark-theme") || settings.gtk_theme_name().is_some_and(|n| n.to_lowercase().contains("dark"))
}

/// The font travels inside the program. It can only be taken from files, so it is unpacked once.
fn add_fonts() {
    let folder = glib::user_cache_dir().join("retag");
    let fonts: [(&str, &[u8]); 2] = [
        ("roboto-flex-latin.ttf", include_bytes!("../../data/fonts/roboto-flex-latin.ttf")),
        ("roboto-flex-latin-ext.ttf", include_bytes!("../../data/fonts/roboto-flex-latin-ext.ttf")),
    ];
    for (name, bytes) in fonts {
        let path = folder.join(name);
        if fs::metadata(&path).map_or(true, |m| m.len() != bytes.len() as u64) {
            // Put in place in one go, for another Retag may be starting right now and must not see half a font
            let part = folder.join(format!("{name}.{}", std::process::id()));
            let _ = fs::create_dir_all(&folder).and_then(|()| fs::write(&part, bytes)).and_then(|()| fs::rename(&part, &path));
        }
        // Without it the text appears in the font of the system
        add_font(&path);
    }
}
#[cfg(target_os = "linux")]
fn add_font(file: &Path) {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::os::unix::ffi::OsStrExt;
    #[link(name = "fontconfig")]
    unsafe extern "C" {
        fn FcConfigAppFontAddFile(config: *mut c_void, file: *const c_char) -> c_int;
    }
    if let Ok(file) = CString::new(file.as_os_str().as_bytes()) {
        unsafe { FcConfigAppFontAddFile(std::ptr::null_mut(), file.as_ptr()) };
    }
}
#[cfg(not(target_os = "linux"))]
fn add_font(file: &Path) {
    use pango::prelude::*;
    if let Some(fonts) = gtk::Label::new(None).pango_context().font_map() {
        let _ = fonts.add_font_file(file);
    }
}
