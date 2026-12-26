//! `program!`, which stamps the parts of a verifier that Anchor ties to `crate::ID`. Each file of
//! this module holds the macro that stamps one part.

mod entrypoint;
mod pause;
mod signature_buffer;
mod vector;

/// Stamps the program's `Verifier` and cluster, the accounts structs that name the program or its
/// cluster, the handlers of the pause, and the entrypoint. Call it once at the crate root, after
/// `declare_id!`, with the program's `SignatureScheme` and the canonical bump of its pause, which a
/// stamped test pins. A scheme that takes a signature buffer adds `signature_buffer`, which also
/// stamps the buffer and the handlers that write it.
#[macro_export]
#[allow(clippy::crate_in_macro_def, reason = "the stamped items belong to the calling program")]
macro_rules! program {
    ($scheme:ty, pause_bump = $pause_bump:literal) => {
        /// The program, as the handlers of `text_verifier` see it.
        pub struct Verifier;

        impl $crate::VerifierProgram for Verifier {
            type Scheme = $scheme;
            type RegistryAccounts = pause::RegistryAccounts;

            const ID: anchor_lang::prelude::Address = crate::ID;
            const CLUSTER: $crate::__private::Cluster = CLUSTER;
        }

        #[cfg(all(feature = "devnet", feature = "mainnet"))]
        compile_error!("Select one cluster: `devnet` or `mainnet`.");
        #[cfg(feature = "devnet")]
        pub const CLUSTER: $crate::__private::Cluster = $crate::__private::Cluster::Devnet;
        #[cfg(feature = "mainnet")]
        pub const CLUSTER: $crate::__private::Cluster = $crate::__private::Cluster::Mainnet;
        // A build without a cluster feature signs `Network: localnet`. A deployed program must not use it.
        #[cfg(not(any(feature = "devnet", feature = "mainnet")))]
        pub const CLUSTER: $crate::__private::Cluster = $crate::__private::Cluster::Localnet;

        $crate::__stamp_vector!();
        $crate::__stamp_pause!($pause_bump);
        $crate::__stamp_entrypoint!();
    };
    ($scheme:ty, pause_bump = $pause_bump:literal, signature_buffer) => {
        $crate::program!($scheme, pause_bump = $pause_bump);
        $crate::__stamp_signature_buffer!();
    };
}
