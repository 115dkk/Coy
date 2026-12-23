//! What the desktop's workbench adds to the calls that were there: options that only a local client may use, and a search that ends when
//! its client no longer waits for it.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Arc;
use std::sync::Mutex;

use mixdog_app_protocol::common::Origin;
use mixdog_app_protocol::rpc::RequestId;
use mixdog_core_api::handle::RequestGuard;
use mixdog_rt::CancellationToken;
use serde_json::Value;

use crate::sharded::lock;

/// Whether a request asks for something that came with the workbench by way of an option. A paired device may call these methods, and
/// may do no more with them than before.
pub(crate) fn has_local_option(method: &str, params: &Value) -> bool {
    match method {
        "git/deleteBranch" => params["input"]["force"] == true,
        "git/showFile" => !params["encoding"].is_null(),
        "git/diff" => !params["context"].is_null(),
        "projectFs/copy" => !params["name"].is_null(),
        "thread/search" => params["includeReason"] == true,
        _ => false,
    }
}

/// The searches of one connection that have no answer yet, by the id of their request.
#[derive(Default)]
pub(crate) struct Searches(Mutex<HashMap<RequestId, CancellationToken>>);

impl Searches {
    /// The token of a search that `$/cancelRequest` can end, kept until the guard goes. `None` for every other request, and for an id
    /// that is in use: that search runs to its end.
    pub(crate) fn accept(
        self: &Arc<Self>,
        method: &str,
        id: &RequestId,
        origin: Origin,
        connection: &CancellationToken,
    ) -> Option<(CancellationToken, RequestGuard)> {
        if method != "projectFs/searchText" || origin != Origin::Local {
            return None;
        }
        let mut searches = lock(&self.0);
        let Entry::Vacant(entry) = searches.entry(id.clone()) else { return None };
        let token = entry.insert(connection.child_token()).clone();
        Some((token, Box::new(Held(Arc::clone(self), id.clone()))))
    }

    /// `$/cancelRequest`: ends the search if it is still under way. Any other id names nothing here.
    pub(crate) fn cancel(&self, params: Option<Value>) {
        let id = params.and_then(|params| serde_json::from_value::<mixdog_app_protocol::CancelRequestParams>(params).ok());
        if let Some(token) = id.and_then(|cancel| lock(&self.0).get(&cancel.id).cloned()) {
            token.cancel();
        }
    }
}

struct Held(Arc<Searches>, RequestId);

impl Drop for Held {
    fn drop(&mut self) {
        lock(&self.0.0).remove(&self.1);
    }
}
