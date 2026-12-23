use std::cmp::min;

use simplex::simplicityhl::elements::LockTime;

use crate::utils::{MAX_BASIS_POINTS, apply_basis_points, mul_div};

/// Elements `MAX_MONEY`. A node rejects a transaction whose explicit outputs add up to more,
/// whatever their assets are.
pub const MAX_MONEY: u64 = 2_100_000_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfferParameters {
    pub collateral_amount: u64,
    pub principal_amount: u64,
    pub loan_expiration_time: u32,
    pub principal_interest_rate: u16,
    pub protocol_fee_rate: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferRepaymentPhase {
    NoRepayments,
    RepayingOfferFee,
    RepayingPrincipal,
    Repaid,
}

pub fn calculate_protocol_fee(fee_amount: u64, protocol_fee_rate: u16) -> u64 {
    apply_basis_points(fee_amount, protocol_fee_rate).unwrap()
}

impl OfferParameters {
    /// Whether an offer on these terms can be accepted, repaid and liquidated. Terms read from
    /// a transaction can hold anything, and the methods below panic on some of the others.
    pub fn is_viable(&self) -> bool {
        self.has_valid_protocol_fee_rate()
            && self.has_valid_debt()
            && self.has_valid_expiration_time()
    }

    /// There is something to repay, and a transaction can pay the total debt.
    fn has_valid_debt(&self) -> bool {
        self.principal_amount > 0
            && apply_basis_points(self.principal_amount, self.principal_interest_rate)
                .ok()
                .and_then(|total_fee| self.principal_amount.checked_add(total_fee))
                .is_some_and(|total_debt| total_debt <= MAX_MONEY)
    }

    fn has_valid_expiration_time(&self) -> bool {
        LockTime::from_height(self.loan_expiration_time).is_ok()
    }

    pub fn has_valid_protocol_fee_rate(&self) -> bool {
        u64::from(self.protocol_fee_rate) <= MAX_BASIS_POINTS
    }

    pub fn get_total_fee(&self) -> u64 {
        apply_basis_points(self.principal_amount, self.principal_interest_rate).unwrap()
    }

    pub fn get_protocol_fee(&self, fee_amount: u64) -> u64 {
        calculate_protocol_fee(fee_amount, self.protocol_fee_rate)
    }

    pub fn get_total_protocol_fee(&self) -> u64 {
        self.get_protocol_fee(self.get_total_fee())
    }

    pub fn get_already_repaid_fee(&self, current_debt: u64) -> u64 {
        let total_fee = self.get_total_fee();
        let already_repaid_amount = self.get_already_repaid_amount(current_debt);

        min(total_fee, already_repaid_amount)
    }

    pub fn get_already_repaid_protocol_fee(&self, current_debt: u64) -> u64 {
        self.get_protocol_fee(self.get_already_repaid_fee(current_debt))
    }

    pub fn get_fee_to_repay(&self, current_debt: u64) -> u64 {
        self.get_total_fee() - self.get_already_repaid_fee(current_debt)
    }

    pub fn get_protocol_fee_to_repay(&self, current_debt: u64) -> u64 {
        self.get_total_protocol_fee() - self.get_already_repaid_protocol_fee(current_debt)
    }

    pub fn get_repaid_fee(&self, current_debt: u64, amount_to_repay: u64) -> u64 {
        let fee_left = self.get_fee_to_repay(current_debt);

        min(fee_left, amount_to_repay)
    }

    /// Protocol share of a repayment, taken as the difference of the rounded cumulative shares
    /// before and after it, exactly as the covenant splits it.
    pub fn get_repaid_protocol_fee(&self, current_debt: u64, amount_to_repay: u64) -> u64 {
        let debt_after = current_debt.saturating_sub(amount_to_repay);

        self.get_already_repaid_protocol_fee(debt_after)
            - self.get_already_repaid_protocol_fee(current_debt)
    }

    pub fn get_repaid_lender_amount(&self, current_debt: u64, amount_to_repay: u64) -> u64 {
        amount_to_repay - self.get_repaid_protocol_fee(current_debt, amount_to_repay)
    }

    pub fn has_lender_vault(&self, current_debt: u64) -> bool {
        self.get_already_repaid_amount(current_debt) > 0
    }

    pub fn has_protocol_fee_vault(&self, current_debt: u64) -> bool {
        self.get_already_repaid_protocol_fee(current_debt) > 0
    }

    pub fn get_total_amount_to_repay(&self) -> u64 {
        self.principal_amount + self.get_total_fee()
    }

    pub fn get_already_repaid_amount(&self, current_debt: u64) -> u64 {
        let total_amount_to_repay = self.get_total_amount_to_repay();

        total_amount_to_repay.saturating_sub(current_debt)
    }

    pub fn get_already_unlocked_collateral(&self, current_debt: u64) -> u64 {
        let already_repaid_debt = self.get_already_repaid_amount(current_debt);

        self.get_collateral_for_principal(already_repaid_debt)
    }

    pub fn get_collateral_for_principal(&self, principal_amount: u64) -> u64 {
        mul_div(
            principal_amount,
            self.collateral_amount,
            self.get_total_amount_to_repay(),
        )
        .unwrap()
    }

    pub fn get_repayment_phase(&self, offer_debt: u64) -> OfferRepaymentPhase {
        let total_amount_to_repay = self.get_total_amount_to_repay();

        if offer_debt >= total_amount_to_repay {
            return OfferRepaymentPhase::NoRepayments;
        }

        if offer_debt == 0 {
            return OfferRepaymentPhase::Repaid;
        }

        let total_fee = self.get_total_fee();
        let repaid_amount = total_amount_to_repay - offer_debt;

        if total_fee > repaid_amount {
            OfferRepaymentPhase::RepayingOfferFee
        } else {
            OfferRepaymentPhase::RepayingPrincipal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_MONEY, OfferParameters, OfferRepaymentPhase};

    fn dummy_lending_offer_parameters(
        principal_amount: u64,
        principal_interest_rate: u16,
    ) -> OfferParameters {
        OfferParameters {
            collateral_amount: 1_000_000,
            principal_amount,
            loan_expiration_time: 100_000,
            principal_interest_rate,
            protocol_fee_rate: 1_000,
        }
    }

    #[test]
    fn get_total_fee_returns_correct_fee_amount() {
        let params = dummy_lending_offer_parameters(1000, 500);

        assert_eq!(params.get_total_fee(), 50);

        let params = dummy_lending_offer_parameters(1000, 0);

        assert_eq!(params.get_total_fee(), 0);

        let params = dummy_lending_offer_parameters(1000, 10000);

        assert_eq!(params.get_total_fee(), 1000);
    }

    #[test]
    fn get_total_protocol_fee_returns_correct_fee_amount() {
        let params = dummy_lending_offer_parameters(1000, 5000);

        assert_eq!(params.get_total_protocol_fee(), 50);

        let params = dummy_lending_offer_parameters(1000, 0);

        assert_eq!(params.get_total_protocol_fee(), 0);

        let params = dummy_lending_offer_parameters(1000, 10000);

        assert_eq!(params.get_total_protocol_fee(), 100);
    }

    #[test]
    fn get_total_amount_to_repay_returns_correct_amount() {
        let params = dummy_lending_offer_parameters(1000, 500);

        assert_eq!(params.get_total_amount_to_repay(), 1050);

        let params = dummy_lending_offer_parameters(1000, 0);

        assert_eq!(params.get_total_amount_to_repay(), 1000);

        let params = dummy_lending_offer_parameters(1000, 10000);

        assert_eq!(params.get_total_amount_to_repay(), 2000);
    }

    #[test]
    fn get_repayment_phase_returns_correct_values() {
        let params = dummy_lending_offer_parameters(1000, 500);

        let total_debt = 1050;

        assert_eq!(
            params.get_repayment_phase(total_debt),
            OfferRepaymentPhase::NoRepayments
        );
        assert_eq!(
            params.get_repayment_phase(total_debt - 10),
            OfferRepaymentPhase::RepayingOfferFee
        );
        assert_eq!(
            params.get_repayment_phase(total_debt - 100),
            OfferRepaymentPhase::RepayingPrincipal
        );
        assert_eq!(params.get_repayment_phase(0), OfferRepaymentPhase::Repaid);
    }

    #[test]
    fn get_already_repaid_amount_returns_correct_values() {
        let params = dummy_lending_offer_parameters(1000, 500);

        let total_debt = 1050;

        assert_eq!(params.get_already_repaid_amount(total_debt), 0);

        let repaid_amount = 10;
        assert_eq!(
            params.get_already_repaid_amount(total_debt - repaid_amount),
            repaid_amount
        );

        let repaid_amount = 250;
        assert_eq!(
            params.get_already_repaid_amount(total_debt - repaid_amount),
            repaid_amount
        );

        assert_eq!(params.get_already_repaid_amount(0), total_debt);
    }

    #[test]
    fn get_fee_to_repay_returns_correct_values() {
        let params = dummy_lending_offer_parameters(1000, 1000);

        let total_debt = 1100;
        let total_fee = 100;

        assert_eq!(params.get_fee_to_repay(total_debt), total_fee);

        let repaid_amount = 50;

        assert_eq!(
            params.get_fee_to_repay(total_debt - repaid_amount),
            total_fee - repaid_amount
        );

        let repaid_amount = 150;

        assert_eq!(params.get_fee_to_repay(total_debt - repaid_amount), 0);
    }

    #[test]
    fn get_protocol_fee_to_repay_returns_correct_values() {
        let params = dummy_lending_offer_parameters(1000, 5000);

        let total_debt = 1500;
        let total_protocol_fee = 50;

        assert_eq!(
            params.get_protocol_fee_to_repay(total_debt),
            total_protocol_fee
        );

        let repaid_amount = 50;
        let repaid_protocol_fee_amount = 5;

        assert_eq!(
            params.get_protocol_fee_to_repay(total_debt - repaid_amount),
            total_protocol_fee - repaid_protocol_fee_amount
        );

        let repaid_amount = 150;
        let repaid_protocol_fee_amount = 15;

        assert_eq!(
            params.get_protocol_fee_to_repay(total_debt - repaid_amount),
            total_protocol_fee - repaid_protocol_fee_amount
        );

        let repaid_amount = 750;

        assert_eq!(
            params.get_protocol_fee_to_repay(total_debt - repaid_amount),
            0
        );
    }

    #[test]
    fn get_repaid_fee_returns_correct_values() {
        let params = dummy_lending_offer_parameters(1000, 1000);

        let total_debt = 1100;
        let total_fee = 100;

        let amount_to_repay = 50;

        assert_eq!(
            params.get_repaid_fee(total_debt, amount_to_repay),
            amount_to_repay
        );

        let amount_to_repay = 150;

        assert_eq!(
            params.get_repaid_fee(total_debt, amount_to_repay),
            total_fee
        );

        let repaid_amount = 75;
        let amount_to_repay = 150;

        assert_eq!(
            params.get_repaid_fee(total_debt - repaid_amount, amount_to_repay),
            total_fee - repaid_amount
        );

        let repaid_amount = 150;
        let amount_to_repay = 150;

        assert_eq!(
            params.get_repaid_fee(total_debt - repaid_amount, amount_to_repay),
            0
        );
    }

    #[test]
    fn get_repaid_protocol_fee_returns_correct_values() {
        let params = dummy_lending_offer_parameters(1000, 5000);

        let total_debt = 1500;
        let total_protocol_fee = 50;

        let amount_to_repay = 50;
        let repaid_protocol_fee_amount = 5;

        assert_eq!(
            params.get_repaid_protocol_fee(total_debt, amount_to_repay),
            repaid_protocol_fee_amount
        );

        let amount_to_repay = 1000;
        let repaid_protocol_fee_amount = total_protocol_fee;

        assert_eq!(
            params.get_repaid_protocol_fee(total_debt, amount_to_repay),
            repaid_protocol_fee_amount
        );

        let repaid_amount = 300;
        let amount_to_repay = 1000;
        let repaid_protocol_fee_amount = 20;

        assert_eq!(
            params.get_repaid_protocol_fee(total_debt - repaid_amount, amount_to_repay),
            repaid_protocol_fee_amount
        );

        let repaid_amount = 600;
        let amount_to_repay = 200;

        assert_eq!(
            params.get_repaid_protocol_fee(total_debt - repaid_amount, amount_to_repay),
            0
        );
    }

    #[test]
    fn get_repaid_protocol_fee_uses_cumulative_rounding() {
        // total_fee = 25, total_protocol_fee = 2
        let params = dummy_lending_offer_parameters(1000, 250);
        let total_debt = params.get_total_amount_to_repay();

        assert_eq!(params.get_total_protocol_fee(), 2);

        let mut debt = total_debt;
        let mut charged = Vec::new();

        for _ in 0..5 {
            charged.push(params.get_repaid_protocol_fee(debt, 5));
            debt -= 5;
        }

        assert_eq!(charged, vec![0, 1, 0, 1, 0]);

        // total_fee = 105, total_protocol_fee = 10; three installments of 35.
        let params = dummy_lending_offer_parameters(1000, 1050);
        let mut debt = params.get_total_amount_to_repay();
        let mut charged = Vec::new();

        for _ in 0..3 {
            charged.push(params.get_repaid_protocol_fee(debt, 35));
            debt -= 35;
        }

        assert_eq!(charged, vec![3, 4, 3]);
    }

    #[test]
    fn get_protocol_fee_to_repay_uses_cumulative_rounding() {
        // total_fee = 25, total_protocol_fee = 2
        let params = dummy_lending_offer_parameters(1000, 250);
        let total_debt = params.get_total_amount_to_repay();

        // floor((25 - 9) / 10) = 1, but nothing has been charged yet.
        assert_eq!(params.get_protocol_fee_to_repay(total_debt - 9), 2);
        assert_eq!(params.get_protocol_fee_to_repay(total_debt - 10), 1);
        assert_eq!(params.get_protocol_fee_to_repay(total_debt - 25), 0);
        assert_eq!(params.get_protocol_fee_to_repay(0), 0);
    }

    #[test]
    fn get_collateral_for_principal_uses_integer_division() {
        let params = dummy_lending_offer_parameters(1000, 500);
        let total_debt = params.get_total_amount_to_repay();

        assert_eq!(params.get_collateral_for_principal(0), 0);
        assert_eq!(params.get_collateral_for_principal(total_debt), 1_000_000);
        // 10 * 1_000_000 / 1050 = 9523
        assert_eq!(params.get_collateral_for_principal(10), 9523);

        let params = OfferParameters {
            collateral_amount: 3_000,
            principal_amount: 10_000,
            loan_expiration_time: 100_000,
            principal_interest_rate: 1_000,
            protocol_fee_rate: 1_000,
        };
        let total_debt = params.get_total_amount_to_repay();

        assert_eq!(total_debt, 11_000);
        assert_eq!(params.get_collateral_for_principal(16), 4);
        assert_eq!(params.get_collateral_for_principal(46), 12);
        assert_eq!(params.get_collateral_for_principal(total_debt), 3_000);
    }

    #[test]
    fn get_already_unlocked_collateral_tracks_repaid_debt() {
        let params = dummy_lending_offer_parameters(1000, 500);
        let total_debt = params.get_total_amount_to_repay();

        assert_eq!(params.get_already_unlocked_collateral(total_debt), 0);
        assert_eq!(params.get_already_unlocked_collateral(0), 1_000_000);
        assert_eq!(
            params.get_already_unlocked_collateral(total_debt - 10),
            params.get_collateral_for_principal(10)
        );

        let params = OfferParameters {
            collateral_amount: 3_000,
            principal_amount: 10_000,
            loan_expiration_time: 100_000,
            principal_interest_rate: 1_000,
            protocol_fee_rate: 1_000,
        };
        let total_debt = params.get_total_amount_to_repay();

        assert_eq!(params.get_already_unlocked_collateral(total_debt), 0);
        assert_eq!(params.get_already_unlocked_collateral(total_debt - 16), 4);
        assert_eq!(params.get_already_unlocked_collateral(total_debt - 46), 12);
        assert_eq!(params.get_already_unlocked_collateral(0), 3_000);
    }

    #[test]
    fn zero_protocol_fee_rate_routes_everything_to_lender() {
        let params = OfferParameters {
            protocol_fee_rate: 0,
            ..dummy_lending_offer_parameters(1000, 1000)
        };
        let total_debt = params.get_total_amount_to_repay();

        assert_eq!(params.get_total_protocol_fee(), 0);
        assert_eq!(params.get_repaid_protocol_fee(total_debt, 50), 0);
        assert_eq!(params.get_repaid_lender_amount(total_debt, 50), 50);
        assert!(params.has_lender_vault(total_debt - 50));
        assert!(!params.has_protocol_fee_vault(total_debt - 50));
        assert!(!params.has_protocol_fee_vault(0));
    }

    #[test]
    fn protocol_fee_vault_appears_with_first_protocol_share() {
        // total_fee = 100, protocol share 10%
        let params = dummy_lending_offer_parameters(1000, 1000);
        let total_debt = params.get_total_amount_to_repay();

        // floor(5 * 0.1) = 0: no protocol share, no protocol fee vault yet.
        assert_eq!(params.get_repaid_protocol_fee(total_debt, 5), 0);
        assert!(!params.has_protocol_fee_vault(total_debt - 5));

        // floor(10 * 0.1) - floor(9 * 0.1) = 1: a 1-unit repayment leaves nothing for the lender.
        assert_eq!(params.get_repaid_protocol_fee(total_debt - 9, 1), 1);
        assert_eq!(params.get_repaid_lender_amount(total_debt - 9, 1), 0);
    }

    #[test]
    fn is_viable_requires_a_debt_that_a_transaction_can_pay() {
        for (principal_amount, principal_interest_rate, expected) in [
            (1, 0, true),
            (0, 1_000, false),
            (MAX_MONEY, 0, true),
            (MAX_MONEY, 1, false),
            (MAX_MONEY + 1, 0, false),
            // The debt is the limit exactly, then one step of the rate above it.
            (2_000_000_000_000_000, 500, true),
            (2_000_000_000_000_000, 501, false),
            // The principal and the fee fit u64, their sum doesn't.
            (u64::MAX, 1, false),
            // The fee alone doesn't fit u64.
            (u64::MAX, u16::MAX, false),
        ] {
            let params = dummy_lending_offer_parameters(principal_amount, principal_interest_rate);

            assert_eq!(params.is_viable(), expected, "{params:?}");
        }
    }

    #[test]
    fn is_viable_requires_an_expiration_height() {
        for (loan_expiration_time, expected) in [
            (0, true),
            (499_999_999, true),
            // From here on a locktime is a timestamp.
            (500_000_000, false),
            (u32::MAX, false),
        ] {
            let params = OfferParameters {
                loan_expiration_time,
                ..dummy_lending_offer_parameters(1_000, 500)
            };

            assert_eq!(params.is_viable(), expected, "{params:?}");
        }
    }

    #[test]
    fn has_valid_protocol_fee_rate_caps_at_full_interest() {
        let params = dummy_lending_offer_parameters(1000, 1000);

        assert!(
            OfferParameters {
                protocol_fee_rate: 10_000,
                ..params
            }
            .has_valid_protocol_fee_rate()
        );
        assert!(
            !OfferParameters {
                protocol_fee_rate: 10_001,
                ..params
            }
            .has_valid_protocol_fee_rate()
        );
    }
}
