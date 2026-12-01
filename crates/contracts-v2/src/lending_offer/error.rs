#[derive(thiserror::Error, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LendingOfferError {
    #[error("The offer accounting does not fit in u64")]
    AccountingOverflow,

    #[error("The time {now} is before the interest start time {start}")]
    TimeBeforeInterestStart { now: u64, start: u64 },

    #[error("A price with {decimals} decimals has no scale that fits in u64")]
    PriceDecimalsTooLarge { decimals: u32 },

    #[error("A partial repayment of {amount} must be above 0 and below the debt of {current_debt}")]
    RepaymentOutOfRange { amount: u64, current_debt: u64 },
}
