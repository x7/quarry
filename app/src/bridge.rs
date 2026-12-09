use std::future::Future;
use std::sync::mpsc::{Receiver, Sender, channel};

use tokio::task::AbortHandle;

use crate::app::App;

pub type Update = Box<dyn FnOnce(&mut App) + Send>;

pub struct Bridge {
    pub rt: tokio::runtime::Runtime,
    tx: Sender<Update>,
    rx: Receiver<Update>,
    ctx: egui::Context,
}

impl Bridge {
    pub fn new(ctx: egui::Context) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().thread_name("quarry-io").build().expect("tokio runtime");
        let (tx, rx) = channel();

        Bridge { rt, tx, rx, ctx }
    }

    pub fn spawn<F, T, D>(&self, fut: F, done: D) -> AbortHandle
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
        D: FnOnce(&mut App, T) + Send + 'static,
    {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let handle = self.rt.spawn(async move {
            let value = fut.await;
            let _ = tx.send(Box::new(move |app: &mut App| done(app, value)));
            ctx.request_repaint();
        });

        handle.abort_handle()
    }

    pub fn drain(&self) -> Vec<Update> {
        self.rx.try_iter().collect()
    }
}
