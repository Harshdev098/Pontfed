//! The conformance check behind `core/secure`, and the check a customer makes
//! before paying fiat. Pure: it only looks at a [`ContractView`].

use crate::{ContractView, Status};

/// What a conforming contract looks like.
#[derive(Debug, Clone)]
pub struct Expected {
    pub federation_id: String,
    pub recipient_key: String,
    pub arbiter_key: String,
    pub arbiter_fee_msat: u64,
    pub fee_keys: Vec<String>,
    pub amount_msat: u64,
    pub timeout_min: u64,
    pub timeout_max: u64,
    pub resolution_min: u64,
    pub resolution_max: u64,
}

/// Every way `c` differs from `e`. Empty means it conforms.
pub fn mismatches(c: &ContractView, e: &Expected) -> Vec<String> {
    let mut bad = Vec::new();
    let mut check = |ok: bool, what: &str| {
        if !ok {
            bad.push(what.to_string());
        }
    };
    check(c.status == Status::Active, "contract is not Active");
    check(c.federation_id == e.federation_id, "federation id differs");
    check(
        c.recipient_key == e.recipient_key,
        "recipient key is not the customer's",
    );
    check(
        c.arbiter_key == e.arbiter_key,
        "arbiter key is not the quoted one",
    );
    check(
        c.arbiter_fee_msat == e.arbiter_fee_msat,
        "arbiter fee differs from the quote",
    );
    check(c.fee_keys == e.fee_keys, "fee keys differ from the quote");
    check(
        c.amount_msat == e.amount_msat,
        "amount differs from the root bitcoin amount",
    );
    check(c.fallback == "refund", "fallback is not Refund");
    check(
        (e.timeout_min..=e.timeout_max).contains(&c.timeout),
        "timeout is outside the schema limits",
    );
    check(
        (e.resolution_min..=e.resolution_max).contains(&c.resolution_period),
        "resolution period is outside the schema limits",
    );
    bad
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> (ContractView, Expected) {
        let view = ContractView {
            escrow_id: "e".into(),
            federation_id: "fed".into(),
            funder_key: "02aa".into(),
            recipient_key: "02bb".into(),
            arbiter_key: "02cc".into(),
            fee_keys: vec!["02dd".into()],
            amount_msat: 60_000_000,
            arbiter_fee_msat: 500_000,
            timeout: 1_000,
            resolution_period: 600,
            fallback: "refund".into(),
            status: Status::Active,
            resolve_by: None,
        };
        let expected = Expected {
            federation_id: "fed".into(),
            recipient_key: "02bb".into(),
            arbiter_key: "02cc".into(),
            arbiter_fee_msat: 500_000,
            fee_keys: vec!["02dd".into()],
            amount_msat: 60_000_000,
            timeout_min: 900,
            timeout_max: 4_500,
            resolution_min: 600,
            resolution_max: 86_400,
        };
        (view, expected)
    }

    #[test]
    fn conforming_contract_has_no_mismatch() {
        let (view, expected) = good();
        assert!(mismatches(&view, &expected).is_empty());
    }

    #[test]
    fn wrong_recipient_is_refused() {
        let (mut view, expected) = good();
        view.recipient_key = "02ee".into();
        assert_eq!(
            mismatches(&view, &expected),
            ["recipient key is not the customer's"]
        );
    }

    #[test]
    fn wrong_federation_id_is_refused() {
        let (mut view, expected) = good();
        view.federation_id = "other".into();
        assert_eq!(mismatches(&view, &expected), ["federation id differs"]);
    }

    #[test]
    fn short_amount_and_split_fallback_are_refused() {
        let (mut view, expected) = good();
        view.amount_msat -= 1;
        view.fallback = "split".into();
        assert_eq!(mismatches(&view, &expected).len(), 2);
    }

    #[test]
    fn timeout_too_early_is_refused() {
        let (mut view, expected) = good();
        view.timeout = 100;
        assert_eq!(
            mismatches(&view, &expected),
            ["timeout is outside the schema limits"]
        );
    }

    #[test]
    fn disputed_contract_is_refused() {
        let (mut view, expected) = good();
        view.status = Status::Disputed;
        assert_eq!(mismatches(&view, &expected), ["contract is not Active"]);
    }
}
