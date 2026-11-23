use solana_hash::Hash;
use solana_keypair::{Keypair, Signer};
use solana_pubkey::Pubkey;
use solana_sanitize::SanitizeError;
use solana_signature::Signature;
use solana_signer::SignerError;

use crate::offchain_message::{MessageFormat, OffchainMessage, SignError, VersionInput, v1};

// V0 message from @solana/kit 8.6.0 `getOffchainMessageV0Encoder`, 130 bytes:
//   [0..16)    signing domain     b"\xffsolana offchain"
//   [16]       version            0
//   [17..49)   application domain GyGKxMyg1p9SsHfm15MkNUu1u9TN2JtTspcdmrtGUdse (secret key [3; 32])
//   [49]       message format     0 (restricted ASCII)
//   [50]       signer count       2
//   [51..83)   signer 1           AKnL4NNf3DGWZJS6cPknBuEGnVsV4A4m5tgebLHaRSZ9 (secret key [1; 32])
//   [83..115)  signer 2           9hSR6S7WPtxmTojgo6GG3k4yDPecgJY292j7xrsUGWBu (secret key [2; 32])
//   [115..117) message length     13 (u16 LE)
//   [117..130) content            b"Hello, world!"
const KIT_V0_SERIALIZED: [u8; 130] = [
    255, 115, 111, 108, 97, 110, 97, 32, 111, 102, 102, 99, 104, 97, 105, 110, 0, 237, 73, 40, 198,
    40, 209, 194, 198, 234, 233, 3, 56, 144, 89, 149, 97, 41, 89, 39, 58, 92, 99, 249, 54, 54, 193,
    70, 20, 172, 135, 55, 209, 0, 2, 138, 136, 227, 221, 116, 9, 241, 149, 253, 82, 219, 45, 60,
    186, 93, 114, 202, 103, 9, 191, 29, 148, 18, 27, 243, 116, 136, 1, 180, 15, 111, 92, 129, 57,
    119, 14, 168, 125, 23, 95, 86, 163, 84, 102, 195, 76, 126, 204, 203, 141, 138, 145, 180, 238,
    55, 162, 93, 246, 15, 91, 143, 201, 179, 148, 13, 0, 72, 101, 108, 108, 111, 44, 32, 119, 111,
    114, 108, 100, 33,
];

#[test]
fn kit_v0_parity() {
    let signer_1 = Keypair::new_from_array([1; 32]).pubkey();
    let signer_2 = Keypair::new_from_array([2; 32]).pubkey();
    let application_domain = Keypair::new_from_array([3; 32]).pubkey().to_bytes();

    let message = OffchainMessage::deserialize(&KIT_V0_SERIALIZED).unwrap();
    assert_eq!(message.get_version(), 0);
    assert_eq!(message.get_format(), MessageFormat::RestrictedAscii);
    assert_eq!(message.get_message().as_slice(), b"Hello, world!");
    assert_eq!(message.get_signers(), [signer_1, signer_2].as_slice());
    assert!(
        matches!(message, OffchainMessage::V0(ref msg) if *msg.get_application_domain() == application_domain)
    );

    let built = OffchainMessage::new(
        VersionInput::V0 {
            format: MessageFormat::RestrictedAscii,
            application_domain,
        },
        &[signer_1, signer_2],
        b"Hello, world!",
    )
    .unwrap();
    assert_eq!(built.serialize().unwrap(), KIT_V0_SERIALIZED);
    assert_eq!(built, message);
}

#[test]
fn v0_format_mismatch() {
    let input = |format| VersionInput::V0 {
        format,
        application_domain: [0; 32],
    };
    let signers = [Pubkey::new_from_array([1; 32])];
    assert_eq!(
        OffchainMessage::new(
            input(MessageFormat::RestrictedAscii),
            &signers,
            "Тестовое сообщение".as_bytes()
        ),
        Err(SanitizeError::InvalidValue),
    );
    assert_eq!(
        OffchainMessage::new(input(MessageFormat::LimitedUtf8), &signers, &[0xff]),
        Err(SanitizeError::InvalidValue),
    );
    assert!(
        OffchainMessage::new(input(MessageFormat::LimitedUtf8), &signers, b"Test Message").is_ok()
    );
}

#[test]
fn v0_ledger_length() {
    let input = VersionInput::V0 {
        format: MessageFormat::RestrictedAscii,
        application_domain: [0; 32],
    };
    let signers = [Pubkey::new_from_array([1; 32])];
    // 1232 - 85 byte preamble for one signer
    let max_message = [b'a'; 1147];
    let message = OffchainMessage::new(input, &signers, &max_message).unwrap();
    assert_eq!(message.serialize().unwrap().len(), 1232);
    assert_eq!(
        OffchainMessage::new(input, &signers, &[b'a'; 1148]),
        Err(SanitizeError::ValueOutOfBounds),
    );
}

#[test]
fn sign_and_verify_v0() {
    let keypair = Keypair::new();
    let message = OffchainMessage::new(
        VersionInput::V0 {
            format: MessageFormat::RestrictedAscii,
            application_domain: [0; 32],
        },
        &[keypair.pubkey()],
        b"Test Message",
    )
    .unwrap();
    let signature = message.sign(&keypair).unwrap();
    assert!(message.verify(&keypair.pubkey(), &signature).unwrap());

    // valid signature from a key that is not in the signer list
    let other = Keypair::new();
    let other_signature = message.sign(&other).unwrap();
    assert!(!message.verify(&other.pubkey(), &other_signature).unwrap());
}

#[test]
fn rejects_invalid_signing_domain_v1() {
    let message = OffchainMessage::new(
        VersionInput::V1,
        &[Pubkey::new_from_array([1; 32])],
        b"Test Message",
    )
    .unwrap();
    let serialized = message.serialize().unwrap();

    for index in 0..OffchainMessage::SIGNING_DOMAIN.len() {
        let mut altered = serialized.clone();
        altered[index] ^= 1;

        assert_eq!(
            OffchainMessage::deserialize(&altered),
            Err(SanitizeError::InvalidValue),
        );
    }
}

#[test]
fn ascii_v1() {
    let signers = [Pubkey::new_from_array([1; 32])];
    let message = OffchainMessage::new(VersionInput::V1, &signers, b"Test Message").unwrap();
    assert_eq!(message.get_version(), 1);
    assert_eq!(message.get_format(), MessageFormat::ExtendedUtf8);
    assert_eq!(message.get_message().as_slice(), b"Test Message");
    assert_eq!(message.get_signers(), signers.as_slice());
    // from @solana/kit 8.6.0 `getOffchainMessageV1Encoder`
    let serialized = [
        255, 115, 111, 108, 97, 110, 97, 32, 111, 102, 102, 99, 104, 97, 105, 110, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 84,
        101, 115, 116, 32, 77, 101, 115, 115, 97, 103, 101,
    ];
    // 5GurJvMAsqBHwjSf2AqkvZ4kGYdbS78waeUcoZ2NYUKB
    let hash = Hash::new_from_array([
        63, 130, 55, 187, 77, 100, 219, 140, 135, 86, 58, 75, 104, 180, 203, 96, 39, 237, 15, 219,
        187, 190, 96, 120, 194, 246, 175, 164, 99, 81, 1, 178,
    ]);
    assert_eq!(message.serialize().unwrap(), serialized);
    assert_eq!(message.hash().unwrap(), hash);
    assert_eq!(message, OffchainMessage::deserialize(&serialized).unwrap());
}

#[test]
fn utf8_v1() {
    let signers = [Pubkey::new_from_array([1; 32])];
    let message =
        OffchainMessage::new(VersionInput::V1, &signers, "Тестовое сообщение".as_bytes()).unwrap();
    assert_eq!(message.get_version(), 1);
    assert_eq!(message.get_format(), MessageFormat::ExtendedUtf8);
    assert_eq!(
        message.get_message().as_slice(),
        "Тестовое сообщение".as_bytes()
    );
    assert_eq!(message.get_signers(), signers.as_slice());
    // from @solana/kit 8.6.0 `getOffchainMessageV1Encoder`
    let serialized = [
        255, 115, 111, 108, 97, 110, 97, 32, 111, 102, 102, 99, 104, 97, 105, 110, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 208,
        162, 208, 181, 209, 129, 209, 130, 208, 190, 208, 178, 208, 190, 208, 181, 32, 209, 129,
        208, 190, 208, 190, 208, 177, 209, 137, 208, 181, 208, 189, 208, 184, 208, 181,
    ];
    // 2XLKTFA8Kwb6vPLSGMpbKJrv9disEWisxLsCo77NXgtk
    let hash = Hash::new_from_array([
        22, 160, 244, 76, 194, 43, 198, 253, 28, 164, 89, 234, 41, 144, 174, 150, 59, 0, 54, 221,
        144, 94, 240, 100, 159, 162, 157, 199, 52, 101, 92, 117,
    ]);
    assert_eq!(message.serialize().unwrap(), serialized);
    assert_eq!(message.hash().unwrap(), hash);
    assert_eq!(message, OffchainMessage::deserialize(&serialized).unwrap());
}

#[test]
fn sign_and_verify_v1() {
    let keypair = Keypair::new();
    let message =
        OffchainMessage::new(VersionInput::V1, &[keypair.pubkey()], b"Test Message").unwrap();
    let signature = message.sign(&keypair).unwrap();
    assert!(message.verify(&keypair.pubkey(), &signature).unwrap());

    // valid signature from a key that is not in the signer list
    let other = Keypair::new();
    let other_signature = message.sign(&other).unwrap();
    assert!(!message.verify(&other.pubkey(), &other_signature).unwrap());
}

#[test]
fn verify_rejects_altered_content_v1() {
    let keypair = Keypair::new();
    let message =
        OffchainMessage::new(VersionInput::V1, &[keypair.pubkey()], b"Test Message").unwrap();
    let signature = message.sign(&keypair).unwrap();

    let altered =
        OffchainMessage::new(VersionInput::V1, &[keypair.pubkey()], b"Test Messagf").unwrap();
    assert!(!altered.verify(&keypair.pubkey(), &signature).unwrap());
}

#[test]
fn verify_rejects_appended_byte_v1() {
    let keypair = Keypair::new();
    let message =
        OffchainMessage::new(VersionInput::V1, &[keypair.pubkey()], b"Test Message").unwrap();
    let signature = message.sign(&keypair).unwrap();

    // v1 has no length field, so the extra byte parses as content
    let mut serialized = message.serialize().unwrap();
    serialized.push(b'!');
    let appended = OffchainMessage::deserialize(&serialized).unwrap();
    assert_eq!(appended.get_message(), b"Test Message!");
    assert!(!appended.verify(&keypair.pubkey(), &signature).unwrap());
}

struct FailingSigner(Pubkey);

impl Signer for FailingSigner {
    fn try_pubkey(&self) -> Result<Pubkey, SignerError> {
        Ok(self.0)
    }

    fn try_sign_message(&self, _message: &[u8]) -> Result<Signature, SignerError> {
        Err(SignerError::Custom("no key".to_string()))
    }

    fn is_interactive(&self) -> bool {
        false
    }
}

#[test]
fn sign_returns_signer_error() {
    let signer = FailingSigner(Pubkey::new_unique());
    let message = OffchainMessage::new(VersionInput::V1, &[signer.0], b"Test Message").unwrap();
    assert_eq!(
        message.sign(&signer),
        Err(SignError::Signer(SignerError::Custom("no key".to_string())))
    );
}

#[test]
fn kit_v1_parity() {
    // V1 message from @solana/kit 8.6.0 `getOffchainMessageV1Encoder`, 95 bytes:
    //   [0..16)  signing domain b"\xffsolana offchain"
    //   [16]     version        1
    //   [17]     signer count   2
    //   [18..50) signer 1       9hSR6S7WPtxmTojgo6GG3k4yDPecgJY292j7xrsUGWBu (secret key [2; 32])
    //   [50..82) signer 2       AKnL4NNf3DGWZJS6cPknBuEGnVsV4A4m5tgebLHaRSZ9 (secret key [1; 32])
    //   [82..95) content        b"Hello, world!"
    let kit_serialized = [
        255, 115, 111, 108, 97, 110, 97, 32, 111, 102, 102, 99, 104, 97, 105, 110, 1, 2, 129, 57,
        119, 14, 168, 125, 23, 95, 86, 163, 84, 102, 195, 76, 126, 204, 203, 141, 138, 145, 180,
        238, 55, 162, 93, 246, 15, 91, 143, 201, 179, 148, 138, 136, 227, 221, 116, 9, 241, 149,
        253, 82, 219, 45, 60, 186, 93, 114, 202, 103, 9, 191, 29, 148, 18, 27, 243, 116, 136, 1,
        180, 15, 111, 92, 72, 101, 108, 108, 111, 44, 32, 119, 111, 114, 108, 100, 33,
    ];
    let signer_1 = Keypair::new_from_array([1; 32]).pubkey();
    let signer_2 = Keypair::new_from_array([2; 32]).pubkey();

    let message = OffchainMessage::deserialize(&kit_serialized).unwrap();
    assert_eq!(message.get_version(), 1);
    assert_eq!(message.get_message().as_slice(), b"Hello, world!");
    assert_eq!(message.get_signers(), [signer_2, signer_1].as_slice());

    let built =
        OffchainMessage::new(VersionInput::V1, &[signer_1, signer_2], b"Hello, world!").unwrap();
    assert_eq!(built.serialize().unwrap(), kit_serialized);
    assert_eq!(built, message);
}

#[test]
fn rejects_offspec_v0() {
    // `solana-offchain-message` 3.x `OffchainMessage::new(0, b"Test Message")`:
    // signing domain, version 0, format 0, length 12 (u16 LE), content.
    let mut offspec_serialized = OffchainMessage::SIGNING_DOMAIN.to_vec();
    offspec_serialized.extend_from_slice(&[0, 0, 12, 0]);
    offspec_serialized.extend_from_slice(b"Test Message");
    // 15 bytes after the version byte, shorter than the v0 header
    assert_eq!(
        OffchainMessage::deserialize(&offspec_serialized),
        Err(SanitizeError::ValueOutOfBounds),
    );
    // The off-spec v0 message format byte (0) is read as the signer count.
    assert_eq!(
        v1::OffchainMessage::deserialize(&offspec_serialized[OffchainMessage::HEADER_LEN..]),
        Err(SanitizeError::InvalidValue),
    );
}

#[test]
fn v1_rejects_v0() {
    // The first application domain byte (237) is read as the signer count.
    assert_eq!(
        v1::OffchainMessage::deserialize(&KIT_V0_SERIALIZED[OffchainMessage::HEADER_LEN..]),
        Err(SanitizeError::ValueOutOfBounds),
    );
}

fn v1_serialized(signers: &[Pubkey], content: &[u8]) -> Vec<u8> {
    let mut data = OffchainMessage::SIGNING_DOMAIN.to_vec();
    data.push(1);
    data.push(signers.len() as u8);
    for signer in signers {
        data.extend_from_slice(signer.as_ref());
    }
    data.extend_from_slice(content);
    data
}

#[test]
fn v1_rejects_unsorted_signers() {
    let low = Pubkey::new_from_array([1; 32]);
    let high = Pubkey::new_from_array([2; 32]);
    assert!(OffchainMessage::deserialize(&v1_serialized(&[low, high], b"hi")).is_ok());
    assert_eq!(
        OffchainMessage::deserialize(&v1_serialized(&[low, low], b"hi")),
        Err(SanitizeError::InvalidValue),
    );
    assert_eq!(
        OffchainMessage::deserialize(&v1_serialized(&[high, low], b"hi")),
        Err(SanitizeError::InvalidValue),
    );
}

#[test]
fn v1_rejects_non_utf8() {
    let signer = Pubkey::new_from_array([1; 32]);
    assert_eq!(
        OffchainMessage::deserialize(&v1_serialized(&[signer], &[0xff])),
        Err(SanitizeError::InvalidValue),
    );
    assert_eq!(
        OffchainMessage::new(VersionInput::V1, &[signer], &[0xff]),
        Err(SanitizeError::InvalidValue),
    );
}

#[test]
fn v0_rejects_length_mismatch() {
    // [115..117) message length, 13 in the kit vector
    let mut short = KIT_V0_SERIALIZED;
    short[115] = 12;
    assert_eq!(
        OffchainMessage::deserialize(&short),
        Err(SanitizeError::InvalidValue),
    );

    let mut appended = KIT_V0_SERIALIZED.to_vec();
    appended.push(b'!');
    assert_eq!(
        OffchainMessage::deserialize(&appended),
        Err(SanitizeError::InvalidValue),
    );
}

#[test]
fn rejects_unknown_format_and_version() {
    // [49] message format, 0..=2 in the spec
    let mut format = KIT_V0_SERIALIZED;
    format[49] = 3;
    assert_eq!(
        OffchainMessage::deserialize(&format),
        Err(SanitizeError::InvalidValue),
    );

    // [16] version, 0 or 1 in the spec
    let mut version = KIT_V0_SERIALIZED;
    version[16] = 2;
    assert_eq!(
        OffchainMessage::deserialize(&version),
        Err(SanitizeError::ValueOutOfBounds),
    );
}

#[test]
fn verify_rejects_bad_signature_from_listed_signer() {
    let keypair = Keypair::new();
    let message =
        OffchainMessage::new(VersionInput::V1, &[keypair.pubkey()], b"Test Message").unwrap();
    let mut bytes: [u8; 64] = message.sign(&keypair).unwrap().into();
    bytes[0] ^= 1;
    assert!(
        !message
            .verify(&keypair.pubkey(), &Signature::from(bytes))
            .unwrap()
    );
    assert!(
        !message
            .verify(&keypair.pubkey(), &Signature::default())
            .unwrap()
    );
}
