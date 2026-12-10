//! [`EvmFactory`] implementation for the EVM in the ZKVM environment.

use alloy_evm::{Database, EvmEnv, EvmFactory};
use alloy_primitives::Address;
use base_common_evm::{
    BaseContext, BaseEvm, BaseHaltReason, BaseSpecId, BaseTransaction, BaseTransactionError,
    Builder, DefaultBase,
};
use base_common_precompiles::AltPqVerifier;
use revm::{
    Context, Inspector,
    context::{BlockEnv, DBErrorMarker, TxEnv},
    context_interface::result::EVMError,
    inspector::NoOpInspector,
};

use super::BaseZkvmPrecompiles;

/// Factory producing [`BaseEvm`]s with ZKVM-accelerated precompile overrides enabled.
#[derive(Debug, Clone, Copy)]
pub struct ZkvmBaseEvmFactory {
    /// Activation registry admin address.
    activation_admin_address: Option<Address>,
    alt_pq_time: Option<u64>,
    alt_sphincs_v2_time: Option<u64>,
}

impl ZkvmBaseEvmFactory {
    /// Creates a new [`ZkvmBaseEvmFactory`].
    pub const fn new() -> Self {
        Self::new_with_activation_admin_address(None)
    }

    /// Creates a new [`ZkvmBaseEvmFactory`] with the given activation registry admin address.
    pub const fn new_with_activation_admin_address(
        activation_admin_address: Option<Address>,
    ) -> Self {
        Self { activation_admin_address, alt_pq_time: None, alt_sphincs_v2_time: None }
    }

    /// Uses the immutable AltLayer verifier timestamp authenticated by the proof's config hash.
    #[must_use]
    pub const fn with_alt_sphincs_v2_time(mut self, time: Option<u64>) -> Self {
        self.alt_sphincs_v2_time = time;
        self
    }

    /// Sets the legacy verifier timestamp.
    #[must_use]
    pub const fn with_alt_pq_time(mut self, time: Option<u64>) -> Self {
        self.alt_pq_time = time;
        self
    }

    /// Returns the activation registry admin address.
    pub const fn activation_admin_address(&self) -> Option<Address> {
        self.activation_admin_address
    }
}

impl Default for ZkvmBaseEvmFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl EvmFactory for ZkvmBaseEvmFactory {
    type Evm<DB: Database, I: Inspector<BaseContext<DB>>> = BaseEvm<DB, I, BaseZkvmPrecompiles>;
    type Context<DB: Database> = BaseContext<DB>;
    type Tx = BaseTransaction<TxEnv>;
    type Error<DBError: DBErrorMarker> = EVMError<DBError, BaseTransactionError>;
    type HaltReason = BaseHaltReason;
    type Spec = BaseSpecId;
    type BlockEnv = BlockEnv;
    type Precompiles = BaseZkvmPrecompiles;

    fn create_evm<DB: Database>(
        &self,
        db: DB,
        input: EvmEnv<BaseSpecId>,
    ) -> Self::Evm<DB, NoOpInspector> {
        let spec_id = input.cfg_env.spec;
        let precompiles = BaseZkvmPrecompiles::for_block(
            spec_id,
            self.activation_admin_address,
            AltPqVerifier::active(self.alt_pq_time, input.block_env.timestamp),
            AltPqVerifier::active(self.alt_sphincs_v2_time, input.block_env.timestamp),
        );
        Context::base()
            .with_db(db)
            .with_block(input.block_env)
            .with_cfg(input.cfg_env)
            .build_with_inspector_and_precompiles(NoOpInspector {}, precompiles)
    }

    fn create_evm_with_inspector<DB: Database, I: Inspector<Self::Context<DB>>>(
        &self,
        db: DB,
        input: EvmEnv<BaseSpecId>,
        inspector: I,
    ) -> Self::Evm<DB, I> {
        let spec_id = input.cfg_env.spec;
        let precompiles = BaseZkvmPrecompiles::for_block(
            spec_id,
            self.activation_admin_address,
            AltPqVerifier::active(self.alt_pq_time, input.block_env.timestamp),
            AltPqVerifier::active(self.alt_sphincs_v2_time, input.block_env.timestamp),
        );
        Context::base()
            .with_db(db)
            .with_block(input.block_env)
            .with_cfg(input.cfg_env)
            .build_with_inspector_and_precompiles(inspector, precompiles)
    }
}

#[cfg(test)]
mod tests {
    use alloy_evm::Evm;
    use alloy_primitives::{Address, Bytes, U256};
    use base_common_evm::{BaseEvmFactory, BaseUpgrade};
    use revm::{
        bytecode::Bytecode,
        context::CfgEnv,
        database::{CacheDB, EmptyDB},
        state::AccountInfo,
    };

    use super::*;

    fn occupied_db(address: Address) -> CacheDB<EmptyDB> {
        let mut db = CacheDB::new(EmptyDB::default());
        // During pre-activation replay, ordinary code already at the address must still return 42.
        let code = Bytecode::new_raw(Bytes::from_static(&[
            0x60, 42, 0x60, 0, 0x52, 0x60, 32, 0x60, 0, 0xf3,
        ]));
        db.insert_account_info(
            address,
            AccountInfo { code_hash: code.hash_slow(), code: Some(code), ..Default::default() },
        );
        db
    }

    #[test]
    fn alt_pq_execution_and_sp1_factories_preserve_historical_dispatch() {
        let wire =
            include_bytes!("../../../../../common/precompiles/testdata/alt-pq/known-answer.bin");
        for (schedule, timestamp, enabled) in [
            (None, 100, false),
            (Some(100), 99, false),
            (Some(100), 100, true),
            (Some(100), 101, true),
            (Some(100), 99, false),
        ] {
            for upgrade in [BaseUpgrade::Fjord, BaseUpgrade::Beryl, BaseUpgrade::Everest] {
                let env = EvmEnv::new(
                    CfgEnv::new_with_spec(BaseSpecId::new(upgrade)).with_chain_id(84538453),
                    BlockEnv { timestamp: U256::from(timestamp), ..Default::default() },
                );
                let execution = BaseEvmFactory::default().with_alt_pq_time(schedule);
                let proof = ZkvmBaseEvmFactory::default().with_alt_pq_time(schedule);
                for valid in [true, false] {
                    let mut data = wire.to_vec();
                    if !valid {
                        data[32] ^= 1;
                    }
                    let data = Bytes::from(data);
                    let a = execution
                        .create_evm(occupied_db(AltPqVerifier::ADDRESS), env.clone())
                        .transact_system_call(Address::ZERO, AltPqVerifier::ADDRESS, data.clone())
                        .unwrap();
                    let b = proof
                        .create_evm(occupied_db(AltPqVerifier::ADDRESS), env.clone())
                        .transact_system_call(Address::ZERO, AltPqVerifier::ADDRESS, data)
                        .unwrap();
                    let mut expected = [0u8; 32];
                    expected[31] = if enabled { u8::from(valid) } else { 42 };
                    assert!(a.result.is_success());
                    assert_eq!(a.result.output().unwrap().as_ref(), &expected);
                    assert_eq!(a.result, b.result);
                    assert_eq!(a.state, b.state);
                }
            }
        }
    }
    #[test]
    fn alt_sphincs_v2_execution_and_sp1_factories_preserve_historical_dispatch() {
        let v2_address = alloy_primitives::address!("0000000000000000000000000000000000010003");
        let wire =
            &include_bytes!("../../../../../common/precompiles/testdata/lean_sphincs_v2.bin")
                [1..5719];

        for (schedule, timestamp, enabled) in [
            (None, 100, false),
            (Some(100), 99, false),
            (Some(100), 100, true),
            (Some(100), 101, true),
            (Some(100), 99, false),
        ] {
            for upgrade in [BaseUpgrade::Fjord, BaseUpgrade::Beryl, BaseUpgrade::Everest] {
                let env = EvmEnv::new(
                    CfgEnv::new_with_spec(BaseSpecId::new(upgrade)).with_chain_id(84538453),
                    BlockEnv { timestamp: U256::from(timestamp), ..Default::default() },
                );
                let execution = BaseEvmFactory::default().with_alt_sphincs_v2_time(schedule);
                let proof = ZkvmBaseEvmFactory::default().with_alt_sphincs_v2_time(schedule);
                for valid in [true, false] {
                    let mut data = wire.to_vec();
                    if !valid {
                        data[36] ^= 1;
                    }
                    let data = Bytes::from(data);
                    let a = execution
                        .create_evm(occupied_db(v2_address), env.clone())
                        .transact_system_call(Address::ZERO, v2_address, data.clone())
                        .unwrap();
                    let b = proof
                        .create_evm(occupied_db(v2_address), env.clone())
                        .transact_system_call(Address::ZERO, v2_address, data)
                        .unwrap();
                    let mut expected = [0u8; 32];
                    expected[31] = if enabled { u8::from(valid) } else { 42 };
                    assert!(a.result.is_success());
                    assert_eq!(a.result.output().unwrap().as_ref(), &expected);
                    assert_eq!(a.result, b.result);
                    assert_eq!(a.state, b.state);
                }
            }
        }
    }
}
