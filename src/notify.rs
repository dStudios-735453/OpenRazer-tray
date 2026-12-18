//! Small bridge that lets the worker wake the UI and refresh the tray without
//! creating a reference cycle with the tray handle.

use std::sync::{Arc, Mutex, MutexGuard};

use ksni::blocking::Handle;

use eframe::egui;

use crate::tray::TrayApp;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Handle to the egui context, attachable after the window has been created.
#[derive(Clone, Default)]
pub struct UiWaker {
    context: Arc<Mutex<Option<egui::Context>>>,
}

impl UiWaker {
    pub fn attach(&self, context: egui::Context) {
        *lock(&self.context) = Some(context);
    }

    pub fn context(&self) -> Option<egui::Context> {
        lock(&self.context).clone()
    }

    pub fn wake(&self) {
        if let Some(context) = self.context() {
            context.request_repaint();
        }
    }
}

/// Used by the worker thread after every state change.
#[derive(Clone)]
pub struct Notifier {
    waker: UiWaker,
    tray: Arc<Mutex<Option<Handle<TrayApp>>>>,
}

impl Notifier {
    pub fn new() -> Self {
        Self {
            waker: UiWaker::default(),
            tray: Arc::new(Mutex::new(None)),
        }
    }

    pub fn waker(&self) -> UiWaker {
        self.waker.clone()
    }

    pub fn attach_ctx(&self, context: egui::Context) {
        self.waker.attach(context);
    }

    pub fn attach_tray(&self, handle: Handle<TrayApp>) {
        *lock(&self.tray) = Some(handle);
    }

    pub fn notify(&self) {
        let tray = lock(&self.tray).clone();
        if let Some(handle) = tray {
            handle.update(|_| {});
        }
        self.waker.wake();
    }
}

impl Default for Notifier {
    fn default() -> Self {
        Self::new()
    }
}
