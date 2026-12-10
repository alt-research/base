# `base-common-precompiles`

Base precompile definitions and fork-specific precompile sets.

## Overview

Provides the Base-specific precompile layer used by the Base EVM. The crate selects the static
Ethereum and Base precompile table for each supported `BaseUpgrade`, and it also owns the Beryl
native precompiles that are installed into a dynamic `PrecompilesMap`.

`BasePrecompiles` is the main entry point. It exposes the static precompile table for a fork, and
`install()` / `install_with_observer()` build the full map used by EVM execution. `BasePrecompiles`
is not a `PrecompileProvider`; plug the installed `PrecompilesMap` into an EVM, not the selector
type. `BasePrecompileSpec` is the small trait bound that lets downstream crates use their own spec
wrapper as long as it converts to and from `BaseUpgrade`. Most EVM users should still go through
the `BasePrecompiles` alias and builders in `base-common-evm`, because those are already wired to
`BaseSpecId` and install the full map.

The crate also exports the ABI types, storage adapters, entry points, and shared token traits for
the native B-20 token system. Those exports cover the activation registry, policy registry, B-20
factory, default B-20 token, stablecoin token, security token, and the reusable role, pause, policy,
permit, and accounting helpers used by those precompiles.

## Behavior

Bedrock, Regolith, Canyon, and Ecotone use the matching Ethereum precompile set for their execution
spec. Fjord adds RIP-7212 secp256r1 verification. Granite and Holocene use the Fjord set with the
Base bn254 pairing input limit. Isthmus adds the Prague BLS12-381 precompiles with Base-specific
limits. Jovian replaces the variable-input bn254 and BLS12-381 entries with tighter Base limits.
Azul adopts Osaka pricing and bounds for MODEXP and P256VERIFY. Beryl uses the same static table as
Azul.

Only the upgrades explicitly mapped by `BasePrecompiles::new_with_spec` are supported. Passing an
unmapped `BaseUpgrade` panics instead of silently inheriting the previous table.

`precompiles()` returns only the static precompile table. `install()` and `install_with_observer()`
build the execution map, and for Beryl they add the native dynamic precompiles. The dynamic layer
installs the B-20 factory, the dynamic B-20 token lookup, the policy registry, and the activation
registry.

The activation registry lives at `0x8453000000000000000000000000000000000001`. It stores feature
flags keyed by `bytes32`, defaults every feature to inactive, and exposes `isActivated(bytes32)`,
`admin()`, `activate(bytes32)`, and `deactivate(bytes32)`. The optional activation admin configured
with `with_activation_admin_address()` is the only account that can change feature state. Without a
configured admin, `admin()` reports the zero address and activation mutations revert as
unauthorized. B-20 tokens, the B-20 factory, and the policy registry all check the registry before
serving their own ABI calls.

The policy registry is the global B-20 policy precompile at
`0x8453000000000000000000000000000000000002`. It creates and manages allowlist and blocklist
policies, supports staged admin transfer and admin renunciation, and provides built-in policies for
"always allow" and "always block" behavior.

The B-20 factory is the singleton precompile at `0xB20F000000000000000000000000000000000000`. It
creates deterministic B-20 token addresses from the caller, variant, and salt. B-20 token addresses
use the `0xb2` prefix with the variant encoded in the address. The default B-20 variant uses 18
decimals, while stablecoin and security variants use 6 decimals.

Default B-20 tokens implement the ERC-20 surface plus roles, pausing, supply caps, memo transfers,
policy hooks, EIP-2612 permits, ERC-5267 domain reporting, and ERC-7572 contract metadata. The
stablecoin variant adds currency metadata. The security variant adds share-ratio accounting,
batched mint and burn operations, security identifiers, and announcement
flows that can execute internal token calls.

## AltLayer devnet leanSPHINCS verifier

A template rollup can enable a wallet-callable verifier at
`0x0000000000000000000000000000000000010001`. Set `config.altPqTime` in the execution genesis and
`alt_pq_time` in the consensus rollup JSON to the same integer L2 timestamp in seconds.
Omission or null leaves the feature off. Zero enables it from genesis. On a historical block before
activation, any ordinary bytecode at that address executes as before. Check the address for existing
use before choosing to activate it.

Call the address using `STATICCALL` with packed bytes `public_key[32] || message[32] || signature[7740]`.
With at least 13,200 execution gas the result is an ABI-encoded 32-byte boolean. Bad signatures and
wrong-sized inputs return zero. Calls below the fixed charge halt out of gas. Wallets should check the
call status, return length and value, and bind the chain, account, nonce and operation to the signed
digest. The gas and address are template parameters. The Geth reference is
[PR #36137 at 937a8408](https://github.com/ethereum/go-ethereum/tree/937a84088dc0c7e6e630a47a65e1b0898107e25f/crypto/leansphincs);
the Rust implementation uses [leanVM 17cb5cc6](https://github.com/leanEthereum/leanVM/tree/17cb5cc6bb9af2321cfff3a50ccbeaf612e0113b/crates/lean_sphincs) without its default features.
Our test distribution contains all 26 Geth verification cases. The Ethereum frame proposal's
reserved `0x81a3` serves a different, claim-only interface.

### Proof configuration

The v1.5.6 proof loader permits mutable rollup inputs for its built-in development chain
(`84538453`). Fixed built-in public chains reject the template timestamp. Execution genesis may
describe a new chain ID, but adding that chain to Base's proof trust configuration requires a
separate registration. Keep the same trusted devnet genesis and timestamp on every node.

Prepare the expected public `rollupConfigHash` from the actual rollup using
`base_proof_primitives::PerChainConfig::proof_hash`. With a timestamp present this value is

```text
keccak256(ASCII("AltLayer/Base/leanSPHINCS/v1") || legacy_config_hash[32] || timestamp_u64_big_endian[8])
```

The TEE journal and SP1 range public values both use this commitment for an opted-in devnet.
Pin it in the verifier together with the matching guest image / verification key before accepting proofs.
Leaving the timestamp absent preserves v1.5.6 config hashes and the contract-managed upgrade schedule.
This interface covers the signature of an operation supplied by a wallet. Existing EOAs, sequencer
keys, bridge keys and proof-system attestation signatures have their own migration paths.

## Usage

Add the dependency to your `Cargo.toml`:

```toml
[dependencies]
base-common-precompiles = { workspace = true }
```

```rust,ignore
use base_common_genesis::BaseUpgrade;
use base_common_precompiles::BasePrecompiles;

let precompiles = BasePrecompiles::new_with_spec(BaseUpgrade::Jovian);
let _active = precompiles.precompiles();
```

Use `install()` when you need the complete execution map, including Beryl native precompiles:

```rust,ignore
use alloy_primitives::address;
use base_common_genesis::BaseUpgrade;
use base_common_precompiles::BasePrecompiles;

let activation_admin = address!("0000000000000000000000000000000000000001");
let precompiles = BasePrecompiles::new_with_spec(BaseUpgrade::Beryl)
    .with_activation_admin_address(Some(activation_admin))
    .install();
```

Downstream EVM crates that use a wrapper spec can pass that wrapper directly as long as it converts
to and from `BaseUpgrade`:

```rust,ignore
use base_common_genesis::BaseUpgrade;
use base_common_evm::BaseSpecId;
use base_common_precompiles::BasePrecompiles;

let precompiles = BasePrecompiles::new_with_spec(BaseSpecId::new(BaseUpgrade::Azul));
let _active = precompiles.precompiles();
```

## License

Licensed under the [MIT License](https://github.com/base/base/blob/main/LICENSE).


## leanSPHINCS with 18-byte hashes

Set `config.altSphincsV2Time` in execution genesis and `alt_sphincs_v2_time` in the rollup config. The SP1/TEE proof hash binds the new timestamp separately from the legacy schedule. The proof loader accepts custom settings on the mutable built-in devnet.

The new verifier uses address `0x0000000000000000000000000000000000010003`.
Input is exactly `public_key[36] || message[36] || signature[5646]`.
A successful verification returns an ABI word of one. Invalid inputs return zero.
The execution charge is 24,000 gas for this experimental template, including malformed inputs.
The schedule is disabled when unspecified. The original verifier at `0x010001` retains
its 32/32/7,740-byte interface and separate activation. Use a new key and signing
implementation for the 18-byte hash profile. The new encoding is incompatible with the old one.

The Go implementation follows [Geth #36137 at 69b0f1d1](https://github.com/ethereum/go-ethereum/tree/69b0f1d1b978c552c3a64a6609ad9ec75e36e00e/crypto/leansphincs).
The Rust verifier follows [the same upstream reference at 164608f](https://github.com/ethereum/lean-sphincs/blob/164608fbb6652e77625b1d024ab85a8c738d808e/evm/sphincs.py).
The gas and address are local template choices. Ethereum’s frame transaction ABI is separate.
