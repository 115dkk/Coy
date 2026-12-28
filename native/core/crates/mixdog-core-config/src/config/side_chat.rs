//! The model picked for all side chats. Only `sideChat/setModel` writes it: a generic settings edit would skip the catalog check.

use mixdog_ai::service::admin_route::is_likely_raw_model_id;
use mixdog_ai::service::routes::canonical_route_provider;
use mixdog_app_protocol::v2::side_chat::SideModel;
use serde_json::Value;
use serde_json::json;

pub const SECTION: &str = "sideChat";

/// The person's choice, not the model that would answer now. An old home or an incomplete choice leaves that to Coy.
pub fn picked(doc: &super::Doc) -> Option<SideModel> {
    read(doc.get(SECTION)?)
}

fn read(section: &Value) -> Option<SideModel> {
    let route = section.get("model")?;
    model(route.get("provider")?.as_str()?, route.get("model")?.as_str()?)
}

pub(crate) fn model(provider: &str, model: &str) -> Option<SideModel> {
    let provider = canonical_route_provider(provider);
    let model = mixdog_js::js_trim(model);
    if provider.is_empty() || provider == "default" || !is_likely_raw_model_id(Some(&Value::from(model))) {
        return None;
    }
    Some(SideModel { provider, model: model.to_owned() })
}

pub(super) fn view(section: &Value) -> Value {
    json!({ "model": read(section) })
}

pub(crate) fn store(doc: &mut super::Doc, choice: Option<SideModel>) {
    super::set_in(doc, &[SECTION, "model"], json!(choice));
}
