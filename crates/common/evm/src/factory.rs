use alloy_evm::{Database, EvmEnv, EvmFactory, precompiles::PrecompilesMap};
use alloy_primitives::Address;
use base_common_precompiles::AltPqVerifier;
use revm::{
    Context, Inspector,
    context::{BlockEnv, DBErrorMarker, TxEnv},
    context_interface::result::EVMError,
    inspector::NoOpInspector,
};

use crate::{
    BaseContext, BaseEvm, BaseHaltReason, BaseSpecId, BaseTransaction, BaseTransactionError,
    Builder, DefaultBase,
};

/// Factory that produces [`BaseEvm`] instances backed by a [`PrecompilesMap`].
///
/// Base precompiles are eagerly flattened into a [`PrecompilesMap`] on construction so that
/// precompile dispatch is a single hash-map lookup rather than a spec-aware branch on every call.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct BaseEvmFactory {
    /// Activation registry admin address.
    activation_admin_address: Option<Address>,
    alt_pq_time: Option<u64>,
    alt_sphincs_v2_time: Option<u64>,
}

impl BaseEvmFactory {
    /// Creates a new [`BaseEvmFactory`] with the given activation registry admin address.
    pub const fn new(activation_admin_address: Option<Address>) -> Self {
        Self { activation_admin_address, alt_pq_time: None, alt_sphincs_v2_time: None }
    }

    /// Enables the template verifier from this chain's configured L2 timestamp.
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

    /// Builds the active registry for an execution or inspector path.
    pub fn block_precompiles<DB: Database>(&self, ctx: &BaseContext<DB>) -> PrecompilesMap {
        let mut result = ctx.precompiles_for_node(self.activation_admin_address);
        if AltPqVerifier::active(self.alt_pq_time, ctx.block.timestamp) {
            AltPqVerifier::install(&mut result);
        }
        if AltPqVerifier::active(self.alt_sphincs_v2_time, ctx.block.timestamp) {
            AltPqVerifier::install_v2(&mut result);
        }
        result
    }

    /// Returns the activation registry admin address.
    pub const fn activation_admin_address(&self) -> Option<Address> {
        self.activation_admin_address
    }

    /// Returns this factory with the activation registry admin address set.
    #[must_use]
    pub const fn with_activation_admin_address(
        mut self,
        activation_admin_address: Option<Address>,
    ) -> Self {
        self.set_activation_admin_address(activation_admin_address);
        self
    }

    /// Sets the activation registry admin address.
    pub const fn set_activation_admin_address(
        &mut self,
        activation_admin_address: Option<Address>,
    ) {
        self.activation_admin_address = activation_admin_address;
    }
}

impl Default for BaseEvmFactory {
    fn default() -> Self {
        Self::new(None)
    }
}

impl EvmFactory for BaseEvmFactory {
    type Evm<DB: Database, I: Inspector<BaseContext<DB>>> = BaseEvm<DB, I, PrecompilesMap>;
    type Context<DB: Database> = BaseContext<DB>;
    type Tx = BaseTransaction<TxEnv>;
    type Error<DBError: DBErrorMarker> = EVMError<DBError, BaseTransactionError>;
    type HaltReason = BaseHaltReason;
    type Spec = BaseSpecId;
    type BlockEnv = BlockEnv;
    type Precompiles = PrecompilesMap;

    fn create_evm<DB: Database>(
        &self,
        db: DB,
        input: EvmEnv<BaseSpecId>,
    ) -> Self::Evm<DB, NoOpInspector> {
        let context =
            Context::base().with_db(db).with_block(input.block_env).with_cfg(input.cfg_env);
        let precompiles = self.block_precompiles(&context);
        context.build_base_with_precompiles(precompiles).with_inspector(NoOpInspector {})
    }

    fn create_evm_with_inspector<DB: Database, I: Inspector<Self::Context<DB>>>(
        &self,
        db: DB,
        input: EvmEnv<BaseSpecId>,
        inspector: I,
    ) -> Self::Evm<DB, I> {
        let context =
            Context::base().with_db(db).with_block(input.block_env).with_cfg(input.cfg_env);
        let precompiles = self.block_precompiles(&context);
        context.build_with_inspector_and_precompiles(inspector, precompiles)
    }
}

#[cfg(test)]
mod tests {
    use alloy_evm::EvmEnv;
    use revm::{
        context::{BlockEnv, CfgEnv},
        database::EmptyDB,
        inspector::NoOpInspector,
    };

    use super::*;
    use crate::BaseUpgrade;

    fn default_env() -> EvmEnv<BaseSpecId> {
        EvmEnv::new(CfgEnv::new_with_spec(BaseSpecId::new(BaseUpgrade::Beryl)), BlockEnv::default())
    }

    #[test]
    fn create_evm_has_inspect_false() {
        let factory = BaseEvmFactory::default();
        let evm = factory.create_evm(EmptyDB::default(), default_env());
        assert!(!evm.inspect);
    }

    #[test]
    fn create_evm_with_inspector_has_inspect_true() {
        let factory = BaseEvmFactory::default();
        let evm =
            factory.create_evm_with_inspector(EmptyDB::default(), default_env(), NoOpInspector {});
        assert!(evm.inspect);
    }
}
