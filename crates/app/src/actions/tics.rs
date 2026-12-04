//! The Toolbox: the tools that answer no one companion. Find tics takes a
//! reply pasted in and finds the shapes of sentence a model repeats in it,
//! read by This Mac's `clanka rpc`.

use super::{client_of, send, take};
use crate::machines::THIS_MAC;
use crate::state::{App, Data, Purpose, Selected, Tics};
use clanka_protocol::{Replies, RpcError, Tics as FindTics};
use serde_json::Value;

/// The Toolbox page, from the sidebar's footer or the Clanka menu, as it was left.
pub fn open_toolbox(app: &mut App) {
    app.menu = None;
    app.selected = Some(Selected::Toolbox);
    if app.tics.is_none() {
        app.tics = Some(Tics {
            reply: rune::TextEdit::new(""),
            found: Data::default(),
        });
    }
}

/// Find tics: the reply in the field, one at a time. A reading still out
/// is dropped: the newer one replaces it.
pub fn find_tics(app: &mut App) {
    let old = app.tics.as_mut().and_then(|t| t.found.loading.take());
    if let (Some(old), Some(client)) = (old, client_of(app, THIS_MAC)) {
        client.abandon(old);
    }
    let Some(reply) = app
        .tics
        .as_ref()
        .map(|t| t.reply.text.trim().to_owned())
        .filter(|r| !r.is_empty())
    else {
        return;
    };
    let sent = send::<FindTics>(
        app,
        THIS_MAC,
        &Replies {
            replies: vec![reply],
        },
        Purpose::Tics,
    );
    if let Some(t) = app.tics.as_mut() {
        t.found.asked(sent);
    }
}

pub(super) fn answer(app: &mut App, id: u64, outcome: Result<Value, RpcError>) {
    if let Some(t) = app.tics.as_mut() {
        take(&mut t.found, id, outcome);
    }
}
