//! Off-chain message signing, to the spec at
//! <https://docs.anza.xyz/proposals/off-chain-message-signing>: v0 and v1, both
//! byte-compatible with `@solana/kit`.

use num_enum::{IntoPrimitive, TryFromPrimitive};
use solana_hash::Hash;
use solana_pubkey::Pubkey;
use solana_sanitize::SanitizeError;
use solana_signature::Signature;
use solana_signer::{Signer, SignerError};

/// `solana_packet::PACKET_DATA_SIZE`, the most a Ledger signs.
const PACKET_DATA_SIZE: usize = 1232;

#[derive(Debug, PartialEq, Eq)]
pub enum SignError {
    Sanitize(SanitizeError),
    Signer(SignerError),
}

impl std::fmt::Display for SignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sanitize(err) => write!(f, "off-chain message is not valid: {err}"),
            Self::Signer(err) => write!(f, "signer failed: {err}"),
        }
    }
}

impl std::error::Error for SignError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sanitize(err) => Some(err),
            Self::Signer(err) => Some(err),
        }
    }
}

impl From<SanitizeError> for SignError {
    fn from(err: SanitizeError) -> Self {
        Self::Sanitize(err)
    }
}

impl From<SignerError> for SignError {
    fn from(err: SignerError) -> Self {
        Self::Signer(err)
    }
}

pub fn is_printable_ascii(data: &[u8]) -> bool {
    data.iter().all(|char| (0x20..=0x7e).contains(char))
}

pub fn is_utf8(data: &[u8]) -> bool {
    std::str::from_utf8(data).is_ok()
}

#[repr(u8)]
#[derive(Debug, PartialEq, Eq, Copy, Clone, TryFromPrimitive, IntoPrimitive)]
pub enum MessageFormat {
    RestrictedAscii,
    LimitedUtf8,
    ExtendedUtf8,
}

pub mod v0 {
    use solana_hash::Hash;
    use solana_pubkey::{PUBKEY_BYTES, Pubkey};
    use solana_sanitize::SanitizeError;
    use solana_sha256_hasher::Hasher;

    use super::{MessageFormat, PACKET_DATA_SIZE, is_printable_ascii, is_utf8};

    #[derive(Debug, PartialEq, Eq, Clone)]
    pub struct OffchainMessage {
        application_domain: [u8; 32],
        format: MessageFormat,
        signers: Vec<Pubkey>,
        message: Vec<u8>,
    }

    impl OffchainMessage {
        /// Application domain (32) + message format (1) + signer count (1).
        pub const HEADER_LEN: usize = 34;
        const MESSAGE_LENGTH_LEN: usize = 2;
        /// Includes the preamble.
        pub const MAX_LEN: usize = u16::MAX as usize;
        /// Includes the preamble.
        pub const MAX_LEN_LEDGER: usize = PACKET_DATA_SIZE;

        pub fn new(
            format: MessageFormat,
            application_domain: [u8; 32],
            signers: &[Pubkey],
            message: &[u8],
        ) -> Result<Self, SanitizeError> {
            Self::check(format, signers.len(), message)?;
            Ok(Self {
                application_domain,
                format,
                signers: signers.to_vec(),
                message: message.to_vec(),
            })
        }

        fn preamble_len(signer_count: usize) -> usize {
            super::OffchainMessage::HEADER_LEN
                .saturating_add(Self::HEADER_LEN)
                .saturating_add(signer_count.saturating_mul(PUBKEY_BYTES))
                .saturating_add(Self::MESSAGE_LENGTH_LEN)
        }

        fn check(
            format: MessageFormat,
            signer_count: usize,
            message: &[u8],
        ) -> Result<(), SanitizeError> {
            if signer_count == 0 || message.is_empty() {
                return Err(SanitizeError::InvalidValue);
            }
            if signer_count > u8::MAX as usize {
                return Err(SanitizeError::ValueOutOfBounds);
            }
            let (max_len, is_valid) = match format {
                MessageFormat::RestrictedAscii => {
                    (Self::MAX_LEN_LEDGER, is_printable_ascii(message))
                }
                MessageFormat::LimitedUtf8 => (Self::MAX_LEN_LEDGER, is_utf8(message)),
                MessageFormat::ExtendedUtf8 => (Self::MAX_LEN, is_utf8(message)),
            };
            if Self::preamble_len(signer_count).saturating_add(message.len()) > max_len {
                return Err(SanitizeError::ValueOutOfBounds);
            }
            if !is_valid {
                return Err(SanitizeError::InvalidValue);
            }
            Ok(())
        }

        /// Appends the body after the signing domain and version byte.
        pub fn serialize(&self, data: &mut Vec<u8>) -> Result<(), SanitizeError> {
            assert!(!self.message.is_empty() && self.message.len() <= u16::MAX as usize);
            assert!(!self.signers.is_empty() && self.signers.len() <= u8::MAX as usize);
            data.reserve(
                Self::preamble_len(self.signers.len())
                    .saturating_sub(super::OffchainMessage::HEADER_LEN)
                    .saturating_add(self.message.len()),
            );
            data.extend_from_slice(&self.application_domain);
            data.push(self.format.into());
            data.push(self.signers.len() as u8);
            for signer in &self.signers {
                data.extend_from_slice(signer.as_ref());
            }
            data.extend_from_slice(&(self.message.len() as u16).to_le_bytes());
            data.extend_from_slice(&self.message);
            Ok(())
        }

        /// Reads the body after the signing domain and version byte.
        pub fn deserialize(data: &[u8]) -> Result<Self, SanitizeError> {
            if data.len() < Self::HEADER_LEN {
                return Err(SanitizeError::ValueOutOfBounds);
            }
            let application_domain =
                <[u8; 32]>::try_from(&data[..32]).map_err(|_| SanitizeError::InvalidValue)?;
            let format =
                MessageFormat::try_from(data[32]).map_err(|_| SanitizeError::InvalidValue)?;
            let signer_count = data[33] as usize;
            let signers_end =
                Self::HEADER_LEN.saturating_add(signer_count.saturating_mul(PUBKEY_BYTES));
            let message_start = signers_end.saturating_add(Self::MESSAGE_LENGTH_LEN);
            if data.len() < message_start {
                return Err(SanitizeError::ValueOutOfBounds);
            }
            let signers = data[Self::HEADER_LEN..signers_end]
                .as_chunks::<PUBKEY_BYTES>()
                .0
                .iter()
                .map(|bytes| Pubkey::new_from_array(*bytes))
                .collect::<Vec<_>>();
            let message_len =
                u16::from_le_bytes([data[signers_end], data[signers_end.saturating_add(1)]])
                    as usize;
            let message = &data[message_start..];
            if message.len() != message_len {
                return Err(SanitizeError::InvalidValue);
            }
            Self::check(format, signers.len(), message)?;
            Ok(Self {
                application_domain,
                format,
                signers,
                message: message.to_vec(),
            })
        }

        /// SHA-256 of the full serialized message.
        pub fn hash(serialized_message: &[u8]) -> Result<Hash, SanitizeError> {
            let mut hasher = Hasher::default();
            hasher.hash(serialized_message);
            Ok(hasher.result())
        }

        pub fn get_application_domain(&self) -> &[u8; 32] {
            &self.application_domain
        }

        pub fn get_format(&self) -> MessageFormat {
            self.format
        }

        pub fn get_message(&self) -> &Vec<u8> {
            &self.message
        }

        pub fn get_signers(&self) -> &[Pubkey] {
            &self.signers
        }
    }
}

pub mod v1 {
    use solana_hash::Hash;
    use solana_pubkey::{PUBKEY_BYTES, Pubkey};
    use solana_sanitize::SanitizeError;
    use solana_sha256_hasher::Hasher;

    use super::{MessageFormat, is_utf8};

    #[derive(Debug, PartialEq, Eq, Clone)]
    pub struct OffchainMessage {
        message: Vec<u8>,
        signers: Vec<Pubkey>,
    }

    impl OffchainMessage {
        /// Signer count (1).
        pub const HEADER_LEN: usize = 1;

        /// Sorts and deduplicates `signers`, as the spec requires.
        pub fn new(message: &[u8], signers: &[Pubkey]) -> Result<Self, SanitizeError> {
            if message.is_empty() || !is_utf8(message) {
                return Err(SanitizeError::InvalidValue);
            }
            let mut signers = signers.to_vec();
            signers.sort_unstable();
            signers.dedup();
            if signers.is_empty() {
                return Err(SanitizeError::InvalidValue);
            }
            if signers.len() > u8::MAX as usize {
                return Err(SanitizeError::ValueOutOfBounds);
            }
            Ok(Self {
                message: message.to_vec(),
                signers,
            })
        }

        /// Appends the body after the signing domain and version byte.
        pub fn serialize(&self, data: &mut Vec<u8>) -> Result<(), SanitizeError> {
            assert!(!self.message.is_empty());
            assert!(!self.signers.is_empty() && self.signers.len() <= u8::MAX as usize);
            data.reserve(
                Self::HEADER_LEN
                    .saturating_add(self.signers.len().saturating_mul(PUBKEY_BYTES))
                    .saturating_add(self.message.len()),
            );
            data.push(self.signers.len() as u8);
            for signer in &self.signers {
                data.extend_from_slice(signer.as_ref());
            }
            data.extend_from_slice(&self.message);
            Ok(())
        }

        /// Reads the body after the signing domain and version byte. Rejects
        /// signers that are not strictly ascending.
        pub fn deserialize(data: &[u8]) -> Result<Self, SanitizeError> {
            if data.len() <= Self::HEADER_LEN {
                return Err(SanitizeError::ValueOutOfBounds);
            }
            let signer_count = data[0] as usize;
            if signer_count == 0 {
                return Err(SanitizeError::InvalidValue);
            }
            let header_len =
                Self::HEADER_LEN.saturating_add(signer_count.saturating_mul(PUBKEY_BYTES));
            if data.len() <= header_len {
                return Err(SanitizeError::ValueOutOfBounds);
            }
            let signers = data[Self::HEADER_LEN..header_len]
                .as_chunks::<PUBKEY_BYTES>()
                .0
                .iter()
                .map(|bytes| Pubkey::new_from_array(*bytes))
                .collect::<Vec<_>>();
            if !signers.windows(2).all(|pair| pair[0] < pair[1]) {
                return Err(SanitizeError::InvalidValue);
            }
            let message = &data[header_len..];
            if is_utf8(message) {
                Ok(Self {
                    message: message.to_vec(),
                    signers,
                })
            } else {
                Err(SanitizeError::InvalidValue)
            }
        }

        /// SHA-256 of the full serialized message.
        pub fn hash(serialized_message: &[u8]) -> Result<Hash, SanitizeError> {
            let mut hasher = Hasher::default();
            hasher.hash(serialized_message);
            Ok(hasher.result())
        }

        pub fn get_message(&self) -> &Vec<u8> {
            &self.message
        }

        pub fn get_format(&self) -> MessageFormat {
            MessageFormat::ExtendedUtf8
        }

        pub fn get_signers(&self) -> &[Pubkey] {
            &self.signers
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[non_exhaustive]
pub enum VersionInput {
    V0 {
        format: MessageFormat,
        application_domain: [u8; 32],
    },
    V1,
}

#[derive(Debug, PartialEq, Eq, Clone)]
#[non_exhaustive]
pub enum OffchainMessage {
    V0(v0::OffchainMessage),
    V1(v1::OffchainMessage),
}

impl OffchainMessage {
    pub const SIGNING_DOMAIN: &'static [u8] = b"\xffsolana offchain";
    /// Signing domain (16) + version (1).
    pub const HEADER_LEN: usize = Self::SIGNING_DOMAIN.len() + 1;

    pub fn new(
        input: VersionInput,
        signers: &[Pubkey],
        message: &[u8],
    ) -> Result<Self, SanitizeError> {
        match input {
            VersionInput::V0 {
                format,
                application_domain,
            } => Ok(Self::V0(v0::OffchainMessage::new(
                format,
                application_domain,
                signers,
                message,
            )?)),
            VersionInput::V1 => Ok(Self::V1(v1::OffchainMessage::new(message, signers)?)),
        }
    }

    pub fn serialize(&self) -> Result<Vec<u8>, SanitizeError> {
        let mut data = Self::SIGNING_DOMAIN.to_vec();
        match self {
            Self::V0(msg) => {
                data.push(0);
                msg.serialize(&mut data)?;
            }
            Self::V1(msg) => {
                data.push(1);
                msg.serialize(&mut data)?;
            }
        }
        Ok(data)
    }

    pub fn deserialize(data: &[u8]) -> Result<Self, SanitizeError> {
        if data.len() <= Self::HEADER_LEN {
            return Err(SanitizeError::ValueOutOfBounds);
        }
        if !data.starts_with(Self::SIGNING_DOMAIN) {
            return Err(SanitizeError::InvalidValue);
        }
        let version = data[Self::SIGNING_DOMAIN.len()];
        let data = &data[Self::HEADER_LEN..];
        match version {
            0 => Ok(Self::V0(v0::OffchainMessage::deserialize(data)?)),
            1 => Ok(Self::V1(v1::OffchainMessage::deserialize(data)?)),
            _ => Err(SanitizeError::ValueOutOfBounds),
        }
    }

    pub fn hash(&self) -> Result<Hash, SanitizeError> {
        match self {
            Self::V0(_) => v0::OffchainMessage::hash(&self.serialize()?),
            Self::V1(_) => v1::OffchainMessage::hash(&self.serialize()?),
        }
    }

    pub fn get_version(&self) -> u8 {
        match self {
            Self::V0(_) => 0,
            Self::V1(_) => 1,
        }
    }

    pub fn get_format(&self) -> MessageFormat {
        match self {
            Self::V0(msg) => msg.get_format(),
            Self::V1(msg) => msg.get_format(),
        }
    }

    pub fn get_message(&self) -> &Vec<u8> {
        match self {
            Self::V0(msg) => msg.get_message(),
            Self::V1(msg) => msg.get_message(),
        }
    }

    pub fn get_signers(&self) -> &[Pubkey] {
        match self {
            Self::V0(msg) => msg.get_signers(),
            Self::V1(msg) => msg.get_signers(),
        }
    }

    pub fn sign(&self, signer: &dyn Signer) -> Result<Signature, SignError> {
        Ok(signer.try_sign_message(&self.serialize()?)?)
    }

    /// `false` for a valid signature from a key not in the signer list.
    pub fn verify(&self, signer: &Pubkey, signature: &Signature) -> Result<bool, SanitizeError> {
        if !self.get_signers().contains(signer) {
            return Ok(false);
        }
        Ok(signature.verify(signer.as_ref(), &self.serialize()?))
    }
}
