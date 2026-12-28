use crate::front;
use crate::pane::Emit;
use crate::template::Store;
use serde_json::Value;
use std::sync::Arc;
use tao::window::Window;

mod webkit;
pub use webkit::WebView;
pub mod snapshot;

pub(crate) trait Renderer: Sized {
    const NAME: &'static str;
    fn attach(window: &Window, store: &Arc<Store>, emit: &Emit, titlebar: f64) -> Result<Self, String>;
    fn watch_key(&self) -> Option<front::Watch>;
    fn push_chart(&self, update: &crate::chart::Update) -> Result<(), String>;
    fn query(&self, script: &str, then: impl Fn(String) + Send + 'static) -> Result<(), String>;
    fn receive(&self, message: &Value) -> Result<(), String>;
    fn restyle(&self, version: u64) -> Result<(), String>;
    fn reload_page(&self, load: u64) -> Result<(), String>;
}
