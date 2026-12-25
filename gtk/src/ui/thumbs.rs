//! Loads thumbnails in the background. The photo asked for last comes first, since that is what is on screen.
use crate::engine::Engine;
use crate::picture::{self, Pixels};
use futures_channel::mpsc::{UnboundedReceiver, unbounded};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

pub struct Wish {
    pub path: PathBuf,
    pub raw: bool,
    pub turn: u8,
    pub width: i32,
}
pub struct Ready {
    pub path: PathBuf,
    pub width: i32,
    pub pixels: Option<Pixels>,
}
type Queue = Arc<(Mutex<Vec<Wish>>, Condvar)>;

pub struct Loader(Queue);
impl Loader {
    pub fn start(engine: &Arc<Engine>) -> (Self, UnboundedReceiver<Ready>) {
        let queue = Queue::default();
        let (tx, rx) = unbounded();
        for _ in 0..4 {
            let (queue, tx, engine) = (queue.clone(), tx.clone(), engine.clone());
            std::thread::spawn(move || loop {
                let wish = {
                    let mut wishes = queue.0.lock().unwrap();
                    loop {
                        if let Some(w) = wishes.pop() {
                            break w;
                        }
                        wishes = queue.1.wait(wishes).unwrap();
                    }
                };
                let pixels = picture::load(&engine, &wish.path, wish.raw, wish.turn, wish.width, false);
                if tx.unbounded_send(Ready { path: wish.path, width: wish.width, pixels }).is_err() {
                    return;
                }
            });
        }
        (Self(queue), rx)
    }
    pub fn ask(&self, wish: Wish) {
        self.0.0.lock().unwrap().push(wish);
        self.0.1.notify_one();
    }
    /// Returns whether it was still waiting to be loaded
    pub fn forget(&self, path: &Path) -> bool {
        let mut wishes = self.0.0.lock().unwrap();
        let before = wishes.len();
        wishes.retain(|w| w.path != path);
        wishes.len() < before
    }
}
