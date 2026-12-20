# lending-session

`Session` uses an Esplora provider, a wallet and an [indexer](../indexer/README.md) client to build transactions. The caller broadcasts them.

- Borrowers can create and remove issuance factories, create and cancel offers, claim principal and repay in full or in part.
- Lenders can accept offers, claim repayments and liquidate overdue loans. For a partially repaid loan, use `liquidate_offer_and_claim_lender_vault` to empty the lender vault in the same transaction that burns the lender NFT.

See the [loan lifecycle tests](tests/full_loan_lifecycle.rs) for examples.

## Tests

[Build the contracts](../contracts/README.md#build) and keep `elementsd` and `electrs` on `PATH`. Export `DATABASE_URL` for a PostgreSQL role with `CREATEDB` (see [`.env.example`](.env.example)).

Each integration test creates its own database and starts a local regtest network and indexer API.

```bash
cargo test -p lending-session -- --test-threads 4
```
