use lending_contracts_v2::lending_account::OfferCreationParamsTuple;
use lending_contracts_v2::lending_offer::{OfferType, SECONDS_PER_YEAR};
use lending_contracts_v2::utils::rate::RATE_SCALE;

use crate::support::case::DispatchCase;
use crate::support::expect::Rejection::Assertion;

use super::case;

/// 32-byte values: edges and a pattern.
fn hashes() -> [[u8; 32]; 3] {
    [
        [0; 32],
        [0xff; 32],
        std::array::from_fn(|index| index as u8),
    ]
}

/// Offer creation params: zeros, the top of u64, a pattern with every byte distinct and typical
/// terms.
fn params() -> [OfferCreationParamsTuple; 4] {
    [
        (0, 0, 0, 0),
        (u64::MAX, u64::MAX, u64::MAX, u64::MAX),
        (
            0x0102_0304_0506_0708,
            0x1112_1314_1516_1718,
            0x2122_2324_2526_2728,
            0x3132_3334_3536_3738,
        ),
        (1_000_000, SECONDS_PER_YEAR / 12, RATE_SCALE / 20, 80_000),
    ]
}

fn flipped(mut hash: [u8; 32], byte: usize) -> [u8; 32] {
    hash[byte] ^= 1;
    hash
}

/// `params` with the term at `index` changed.
fn with_term_changed(params: OfferCreationParamsTuple, index: usize) -> OfferCreationParamsTuple {
    let (a, b, c, d) = params;
    let mut terms = [a, b, c, d];
    terms[index] ^= 1;

    (terms[0], terms[1], terms[2], terms[3])
}

#[test]
fn rejects_unknown_function() {
    case::metadata_len_reference()
        .unknown_function()
        .rejects(Assertion);
}

// 0. metadata_len
#[test]
fn metadata_len_matches_sdk() {
    let case = case::metadata_len_reference();
    let expected_len = case.expected_len();

    case.accepts();

    for other in [expected_len.wrapping_add(1), expected_len.wrapping_sub(1)] {
        case.clone().expect_len(other).rejects(Assertion);
    }
}

// 1. contract_id
#[test]
fn contract_id_matches_sdk() {
    for tapleaf_hash in hashes() {
        let case = case::contract_id_reference(tapleaf_hash);
        let expected_contract_id = case.expected_contract_id();

        case.accepts();

        for other in [
            expected_contract_id.wrapping_add(1),
            expected_contract_id.wrapping_sub(1),
        ] {
            case.clone().expect_contract_id(other).rejects(Assertion);
        }
    }
}

/// The contract ID is the first 4 bytes of the tapleaf hash, and only them.
#[test]
fn contract_id_takes_first_four_bytes() {
    for tapleaf_hash in hashes() {
        let case = case::contract_id_reference(tapleaf_hash);

        for byte in 0..4 {
            case.clone()
                .with_tapleaf_hash(flipped(case.tapleaf_hash(), byte))
                .rejects(Assertion);
        }

        for byte in 4..32 {
            case.clone()
                .with_tapleaf_hash(flipped(case.tapleaf_hash(), byte))
                .accepts();
        }
    }
}

// 2. metadata_script_hash
#[test]
fn metadata_script_hash_matches_sdk() {
    for contract_id in [0, u32::MAX, 0x0102_0304] {
        for offer_type in OfferType::ALL {
            for params in params() {
                let case = case::metadata_script_hash_reference(contract_id, offer_type, params);
                let expected_hash = case.expected_hash();

                case.accepts();
                case.expect_hash(flipped(expected_hash, 0))
                    .rejects(Assertion);
            }
        }
    }
}

#[test]
fn metadata_script_hash_covers_every_field() {
    for offer_type in OfferType::ALL {
        for params in params() {
            let case = case::metadata_script_hash_reference(0x0102_0304, offer_type, params);

            case.clone()
                .with_contract_id(case.contract_id() ^ 1)
                .rejects(Assertion);

            let other_type = match offer_type {
                OfferType::Borrower => OfferType::Lender,
                OfferType::Lender => OfferType::Borrower,
            };
            case.clone().with_offer_type(other_type).rejects(Assertion);

            for term in 0..4 {
                case.clone()
                    .with_params(with_term_changed(case.params(), term))
                    .rejects(Assertion);
            }
        }
    }
}
