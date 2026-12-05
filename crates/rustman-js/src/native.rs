use boa_engine::{Context, JsResult, JsString, JsValue, NativeFunction, js_string};
use hmac::{Hmac, KeyInit, Mac};
use md5::Md5;
use sha1::{Digest, Sha1};
use sha2::{Sha224, Sha256, Sha384, Sha512};

pub(crate) fn register(context: &mut Context) -> JsResult<()> {
    context.register_global_callable(
        js_string!("__digest"),
        2,
        NativeFunction::from_fn_ptr(digest),
    )?;
    context.register_global_callable(js_string!("__hmac"), 3, NativeFunction::from_fn_ptr(hmac))?;
    context.register_global_callable(
        js_string!("__uuid4"),
        0,
        NativeFunction::from_fn_ptr(uuid4),
    )?;
    Ok(())
}

fn digest(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let algorithm = text_arg(args, 0, context)?;
    let message = bytes_arg(args, 1, context, "digest")?;
    let hash = hash(&algorithm, &message).ok_or_else(|| unknown_algorithm(&algorithm))?;
    Ok(hex_value(&hash))
}

fn hmac(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let algorithm = text_arg(args, 0, context)?;
    let key = bytes_arg(args, 1, context, "hmac key")?;
    let message = bytes_arg(args, 2, context, "hmac message")?;
    let mac = mac(&algorithm, &key, &message).ok_or_else(|| unknown_algorithm(&algorithm))?;
    Ok(hex_value(&mac))
}

fn uuid4(_: &JsValue, _: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(JsString::from(
        uuid::Uuid::new_v4().to_string(),
    )))
}

pub(crate) fn hash(algorithm: &str, message: &[u8]) -> Option<Vec<u8>> {
    Some(match algorithm {
        "MD5" => Md5::digest(message).to_vec(),
        "SHA1" => Sha1::digest(message).to_vec(),
        "SHA224" => Sha224::digest(message).to_vec(),
        "SHA256" => Sha256::digest(message).to_vec(),
        "SHA384" => Sha384::digest(message).to_vec(),
        "SHA512" => Sha512::digest(message).to_vec(),
        _ => return None,
    })
}

pub(crate) fn mac(algorithm: &str, key: &[u8], message: &[u8]) -> Option<Vec<u8>> {
    fn run<M: Mac + KeyInit>(key: &[u8], message: &[u8]) -> Vec<u8> {
        let mut mac = <M as KeyInit>::new_from_slice(key).expect("HMAC takes keys of any length");
        mac.update(message);
        mac.finalize().into_bytes().to_vec()
    }
    Some(match algorithm {
        "MD5" => run::<Hmac<Md5>>(key, message),
        "SHA1" => run::<Hmac<Sha1>>(key, message),
        "SHA224" => run::<Hmac<Sha224>>(key, message),
        "SHA256" => run::<Hmac<Sha256>>(key, message),
        "SHA384" => run::<Hmac<Sha384>>(key, message),
        "SHA512" => run::<Hmac<Sha512>>(key, message),
        _ => return None,
    })
}

fn unknown_algorithm(name: &str) -> boa_engine::JsError {
    boa_engine::JsNativeError::typ()
        .with_message(format!("unknown hash algorithm {name}"))
        .into()
}

fn text_arg(args: &[JsValue], index: usize, context: &mut Context) -> JsResult<String> {
    let value = args.get(index).cloned().unwrap_or(JsValue::undefined());
    Ok(value.to_string(context)?.to_std_string_escaped())
}

fn bytes_arg(
    args: &[JsValue],
    index: usize,
    context: &mut Context,
    what: &str,
) -> JsResult<Vec<u8>> {
    let hex = text_arg(args, index, context)?;
    decode_hex(&hex).ok_or_else(|| {
        boa_engine::JsNativeError::typ()
            .with_message(format!("{what} is not hexadecimal"))
            .into()
    })
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) || !hex.is_ascii() {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}

fn hex_value(bytes: &[u8]) -> JsValue {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    JsValue::from(JsString::from(hex))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn digests_match_the_published_vectors_for_abc() {
        let cases = [
            ("MD5", "900150983cd24fb0d6963f7d28e17f72"),
            ("SHA1", "a9993e364706816aba3e25717850c26c9cd0d89d"),
            (
                "SHA224",
                "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7",
            ),
            (
                "SHA256",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                "SHA384",
                "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7",
            ),
            (
                "SHA512",
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
            ),
        ];
        for (algorithm, expected) in cases {
            assert_eq!(
                hex(&hash(algorithm, b"abc").unwrap()),
                expected,
                "{algorithm}"
            );
        }
    }

    #[test]
    fn hmacs_match_the_rfc_vectors() {
        let key = [0x0b; 20];
        assert_eq!(
            hex(&mac("SHA256", &key, b"Hi There").unwrap()),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hex(&mac("SHA1", &key, b"Hi There").unwrap()),
            "b617318655057264e28bc0b6fb378c8ef146be00"
        );
        assert_eq!(
            hex(&mac("MD5", &[0x0b; 16], b"Hi There").unwrap()),
            "9294727a3638bb1c13f48ef8158bfc9d"
        );
    }

    #[test]
    fn an_unknown_algorithm_is_none() {
        assert!(hash("CRC32", b"").is_none());
        assert!(mac("CRC32", b"", b"").is_none());
    }

    #[test]
    fn hex_decoding_rejects_odd_and_non_hex_input() {
        assert_eq!(decode_hex("00ff"), Some(vec![0, 255]));
        assert_eq!(decode_hex("abc"), None);
        assert_eq!(decode_hex("zz"), None);
        assert_eq!(decode_hex("é"), None);
    }
}
