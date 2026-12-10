//! Opt-in AltLayer template leanSPHINCS verifier.
use alloy_evm::precompiles::{DynPrecompile, PrecompilesMap};
use alloy_primitives::{Address, Bytes, U256, keccak256};
use lean_sphincs::{LeanSphincsPublicKey, LeanSphincsSignature, SIG_SIZE, verify};
use revm::precompile::{
    PrecompileHalt, PrecompileId, PrecompileOutput, PrecompileResult, u64_to_address,
};

#[path = "lean_sphincs_v2.rs"]
mod lean_sphincs_v2;

/// Wallet-callable verifier pinned to the flat signature predicate of upstream Geth PR #36137.
#[derive(Debug)]
pub struct AltPqVerifier;

impl AltPqVerifier {
    /// Experimental template address. The Ethereum proposal's claim-only address has a separate interface.
    pub const ADDRESS: Address = u64_to_address(0x010001);
    /// Fixed call charge, including wrong-sized inputs.
    pub const GAS: u64 = 13_200;

    /// Activation uses L2 block timestamp in seconds, independently of Base's upgrade ladder.
    pub fn active(time: Option<u64>, block_timestamp: U256) -> bool {
        time.is_some_and(|at| block_timestamp >= U256::from(at))
    }

    /// Adds the same verifier to the warm membership and the dispatch map.
    pub fn install(map: &mut PrecompilesMap) {
        let precompile =
            DynPrecompile::new(PrecompileId::custom("ALT_LEANSPHINCS_VERIFY"), |input| {
                Self::run(input.data, input.gas, input.reservoir)
            });
        map.extend_precompiles([(Self::ADDRESS, precompile)]);
    }

    /// Installs the independent verifier for the 18-byte hash profile.
    pub fn install_v2(map: &mut PrecompilesMap) {
        let precompile =
            DynPrecompile::new(PrecompileId::custom("ALT_LEANSPHINCS_V2_VERIFY"), |input| {
                const GAS: u64 = 24_000;
                if input.gas < GAS {
                    return Ok(PrecompileOutput::halt(PrecompileHalt::OutOfGas, input.reservoir));
                }
                let mut word = [0; 32];
                word[31] = u8::from(lean_sphincs_v2::verify_wire(input.data));
                Ok(PrecompileOutput::new(GAS, Bytes::copy_from_slice(&word), input.reservoir))
            });
        map.extend_precompiles([(
            alloy_primitives::address!("0000000000000000000000000000000000010003"),
            precompile,
        )]);
    }

    /// Verifies the supplied packed bytes and returns a 32-byte boolean for well-funded calls.
    pub fn run(data: &[u8], gas: u64, reservoir: u64) -> PrecompileResult {
        if gas < Self::GAS {
            return Ok(PrecompileOutput::halt(PrecompileHalt::OutOfGas, reservoir));
        }
        let mut word = [0u8; 32];
        word[31] = u8::from(Self::verify_wire(data));
        Ok(PrecompileOutput::new(Self::GAS, Bytes::copy_from_slice(&word), reservoir))
    }

    /// Decodes one 32-byte key, one 32-byte digest and one canonical-size signature.
    pub fn verify_wire(data: &[u8]) -> bool {
        let Some((key, rest)) = data.split_first_chunk::<32>() else { return false };
        let Some((message, proof)) = rest.split_first_chunk::<32>() else { return false };
        let Ok(signature) = <&[u8; SIG_SIZE]>::try_from(proof) else { return false };
        verify(
            &LeanSphincsPublicKey::from_bytes(key),
            message,
            &LeanSphincsSignature::from_bytes(signature),
        )
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::hex;
    use miniz_oxide::inflate::decompress_to_vec_zlib;
    use serde_json::Value;

    use super::*;

    // All verify/* cases of ethereum/go-ethereum@937a8408, derived from EthLib@03547dd8.
    // Geth's bool API maps four malformed-length, null expectations to false.
    #[test]
    fn alt_pq_geth_verification_vectors_and_gas() {
        let json =
            decompress_to_vec_zlib(include_bytes!("../testdata/alt-pq/verify.json.zlib")).unwrap();
        let vectors: Vec<Value> = serde_json::from_slice(&json).unwrap();
        assert_eq!(vectors.len(), 26);
        for vector in vectors {
            let data = hex::decode(vector["input"].as_str().unwrap()).unwrap();
            let mut word = [0u8; 32];
            word[31] = u8::from(vector["expected"].as_bool().unwrap());
            let output = AltPqVerifier::run(&data, AltPqVerifier::GAS, 17).unwrap();
            assert!(output.is_success(), "{}", vector["name"]);
            assert_eq!(output.bytes.as_ref(), &word, "{}", vector["name"]);
            assert_eq!(output.gas_used, AltPqVerifier::GAS);
            assert_eq!(output.reservoir, 17);
        }
        for input in [&[][..], &include_bytes!("../testdata/alt-pq/known-answer.bin")[..]] {
            let out = AltPqVerifier::run(input, AltPqVerifier::GAS - 1, 17).unwrap();
            assert_eq!(out.halt_reason(), Some(&PrecompileHalt::OutOfGas));
        }
    }
}
