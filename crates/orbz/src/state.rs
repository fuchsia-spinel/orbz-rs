//! Engine state kept in the interpreter's `user` slot.

use crate::crypto::CryptoState;
use crate::netobj::{NetOptions, NetState};
use torquescript::Interp;

pub struct EngineState {
    pub net: NetState,
    pub crypto: CryptoState,
    pub browse: crate::browse::BrowseState,
}

pub fn init(it: &mut Interp, net: NetOptions, crypto: CryptoState) {
    init_with(it, NetState::new(net), crypto);
}

/// Like [`init`] with a prepared network state (tests use this to supply their own connector).
pub fn init_with(it: &mut Interp, net: NetState, crypto: CryptoState) {
    it.user = Some(Box::new(EngineState { net, crypto, browse: Default::default() }));
}

/// Access the engine state. Panics if [`init`] was not called (programming error).
pub fn state(it: &mut Interp) -> &mut EngineState {
    it.user
        .as_mut()
        .and_then(|u| u.downcast_mut::<EngineState>())
        .expect("orbz::install() was not called on this interpreter")
}
