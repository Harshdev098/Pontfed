//! The demo arbiter policy. THIS IS A LABELLED PLACEHOLDER, NOT ARBITRATION.
//!
//! It looks at one fact: does the chain hold a valid `swap/fiat_sent`? The
//! customer signs that event itself, and no fiat exists in this demo, so a
//! dishonest customer could always claim to have paid. A real arbiter needs
//! evidence, which is outside Pontmore and outside this demo.

use escrow_adapter::Ruling;
use pontmore_core::action::Effect;
use pontmore_core::chain::State;

pub const POLICY_ID: &str = "pontfed-demo-placeholder@1";

pub fn ruling(state: &State) -> Ruling {
    if state.payment_reference.is_some() {
        Ruling::Release
    } else {
        Ruling::Refund
    }
}

pub fn effect(ruling: Ruling) -> Effect {
    match ruling {
        Ruling::Release => Effect::AuthorizeSettlement,
        Ruling::Refund => Effect::AuthorizeRefund,
    }
}
