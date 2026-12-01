use crate::lending_offer::{LendingOfferError, LendingOfferStorage};
use crate::utils::rate::RATE_SCALE;

pub const SECONDS_PER_YEAR: u64 = 31_536_000;

/// Interest on `remaining_principal` at the annual `interest_rate` from `start_time` to
/// `end_time`, rounded down, as the contract computes it. An `interest_rate` of [`RATE_SCALE`] is
/// 100% a year.
///
/// # Errors
/// Returns [`LendingOfferError::TimeBeforeInterestStart`] if `end_time` is before `start_time` and
/// [`LendingOfferError::AccountingOverflow`] if the interest does not fit in u64.
pub fn accumulated_fees(
    remaining_principal: u64,
    interest_rate: u64,
    start_time: u64,
    end_time: u64,
) -> Result<u64, LendingOfferError> {
    let elapsed =
        end_time
            .checked_sub(start_time)
            .ok_or(LendingOfferError::TimeBeforeInterestStart {
                now: end_time,
                start: start_time,
            })?;

    // An interest that fits in u64 comes from a product below 2^64 * SECONDS_PER_YEAR * RATE_SCALE,
    // which fits in u128. A product that overflows u128 gives an interest the contract rejects too.
    let interest = (u128::from(remaining_principal) * u128::from(interest_rate))
        .checked_mul(u128::from(elapsed))
        .map(|product| product / (u128::from(SECONDS_PER_YEAR) * u128::from(RATE_SCALE)))
        .ok_or(LendingOfferError::AccountingOverflow)?;

    u64::try_from(interest).map_err(|_| LendingOfferError::AccountingOverflow)
}

/// What the borrower owes at some moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Debt {
    /// The unpaid interest of earlier periods plus the interest accrued since then.
    pub interest_due: u64,
    /// The remaining principal plus `interest_due`.
    pub current_debt: u64,
}

/// How a partial repayment splits between the interest and the principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repayment {
    /// The part of the payment that covers the interest due.
    pub repaid_fees: u64,
    /// The rest of the payment, which repays principal.
    pub repaid_principal: u64,
    /// The interest due that the payment leaves unpaid.
    pub unpaid_interest_after: u64,
}

impl Debt {
    /// A partial repayment of `principal_to_repay`, which covers the interest first.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::RepaymentOutOfRange`] unless `principal_to_repay` is above 0
    /// and below the current debt.
    pub fn partial_repayment(
        &self,
        principal_to_repay: u64,
    ) -> Result<Repayment, LendingOfferError> {
        if principal_to_repay == 0 || principal_to_repay >= self.current_debt {
            return Err(LendingOfferError::RepaymentOutOfRange {
                amount: principal_to_repay,
                current_debt: self.current_debt,
            });
        }

        let repaid_fees = principal_to_repay.min(self.interest_due);

        Ok(Repayment {
            repaid_fees,
            repaid_principal: principal_to_repay - repaid_fees,
            unpaid_interest_after: self.interest_due - repaid_fees,
        })
    }
}

impl LendingOfferStorage {
    /// Interest accrues from the last repayment, or from the acceptance when nothing has been
    /// repaid yet.
    #[must_use]
    pub fn interest_start_time(&self) -> u64 {
        match self.state.last_repayment_time {
            0 => self.state.offer_acceptance_time,
            last_repayment_time => last_repayment_time,
        }
    }

    /// The interest accrued on the remaining principal since the interest start time until `now`.
    ///
    /// # Errors
    /// Returns an error if `now` is before the interest start time or the interest overflows.
    pub fn accrued_interest(&self, now: u64) -> Result<u64, LendingOfferError> {
        accumulated_fees(
            self.remaining_principal()?,
            self.terms.interest_rate,
            self.interest_start_time(),
            now,
        )
    }

    /// The interest the borrower owes at `now`: the unpaid interest of earlier periods plus the
    /// interest accrued since then.
    ///
    /// # Errors
    /// Returns an error if `now` is before the interest start time or the interest overflows.
    pub fn interest_due(&self, now: u64) -> Result<u64, LendingOfferError> {
        self.state
            .unpaid_interest
            .checked_add(self.accrued_interest(now)?)
            .ok_or(LendingOfferError::AccountingOverflow)
    }

    /// The whole debt for the given `interest_due`: the remaining principal plus the interest.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::AccountingOverflow`] if the debt exceeds u64.
    pub fn current_debt(&self, interest_due: u64) -> Result<u64, LendingOfferError> {
        self.remaining_principal()?
            .checked_add(interest_due)
            .ok_or(LendingOfferError::AccountingOverflow)
    }

    /// The debt at `now`.
    ///
    /// # Errors
    /// Returns an error if `now` is before the interest start time or the debt overflows.
    pub fn debt_at(&self, now: u64) -> Result<Debt, LendingOfferError> {
        let interest_due = self.interest_due(now)?;

        Ok(Debt {
            interest_due,
            current_debt: self.current_debt(interest_due)?,
        })
    }
}
