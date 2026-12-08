use simplex::simplicityhl::elements::AssetId;
use simplex::simplicityhl::elements::hashes::sha256;

/// `N` bytes the contracts read or hash, written field by field in order: a bool is one byte
/// (0 or 1), an integer is big-endian and an asset id is 32 bytes.
#[must_use]
pub(crate) struct Preimage<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Preimage<N> {
    pub(crate) fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    /// # Panics
    /// Panics if `bytes` do not fit in the `N` bytes.
    pub(crate) fn bytes(mut self, bytes: &[u8]) -> Self {
        let end = self.len + bytes.len();

        self.bytes[self.len..end].copy_from_slice(bytes);
        self.len = end;

        self
    }

    pub(crate) fn bool(self, value: bool) -> Self {
        self.bytes(&[u8::from(value)])
    }

    pub(crate) fn u32(self, value: u32) -> Self {
        self.bytes(&value.to_be_bytes())
    }

    pub(crate) fn u64(self, value: u64) -> Self {
        self.bytes(&value.to_be_bytes())
    }

    pub(crate) fn u64s(self, values: impl IntoIterator<Item = u64>) -> Self {
        values.into_iter().fold(self, Self::u64)
    }

    pub(crate) fn asset_id(self, asset_id: AssetId) -> Self {
        self.bytes(&asset_id.to_byte_array())
    }

    /// # Panics
    /// Panics if fewer than `N` bytes were written.
    #[must_use]
    pub(crate) fn finish(self) -> [u8; N] {
        assert_eq!(self.len, N, "the preimage is {N} bytes long");

        self.bytes
    }

    /// SHA256 of the [`finish`](Self::finish)ed bytes.
    #[must_use]
    pub(crate) fn sha256(self) -> [u8; 32] {
        sha256::Hash::hash(&self.finish()).to_byte_array()
    }
}
