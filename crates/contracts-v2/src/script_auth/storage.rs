use crate::utils::program::SingleSlotStorage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptAuthStorage {
    pub auth_script_hash: [u8; 32],
}

impl SingleSlotStorage for ScriptAuthStorage {
    fn slot(&self) -> [u8; 32] {
        self.auth_script_hash
    }
}
