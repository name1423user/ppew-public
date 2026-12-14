//! .p12 の読み込みと、CMS（PKCS#7 detached）の組み立て。鍵は RSA（PKCS#1 v1.5）か P-256（ECDSA）、ダイジェストは SHA-256。

use cms::builder::{SignedDataBuilder, SignerInfoBuilder};
use cms::cert::{CertificateChoices, IssuerAndSerialNumber};
use cms::signed_data::{EncapsulatedContentInfo, SignerIdentifier};
use p12_keystore::{KeyStore, Pkcs12ImportPolicy};
use p256::pkcs8::DecodePrivateKey;
use rsa::pkcs1v15::SigningKey as RsaSigningKey;
use sha2::Sha256;
use x509_cert::Certificate;
use x509_cert::attr::{Attribute, AttributeValue};
use x509_cert::der::asn1::SetOfVec;
use x509_cert::der::{Decode, Encode, oid::ObjectIdentifier};
use x509_cert::spki::AlgorithmIdentifierOwned;
use x509_cert::time::Time;
use zeroize::Zeroizing;

use super::{SignError, SignTime};
use crate::load::{Limit, Limits};

const ID_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1");
const ID_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1");
const ID_SIGNING_TIME: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.5");
const OID_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const OID_EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");

enum Key {
    Rsa(Box<RsaSigningKey<Sha256>>),
    P256(Box<p256::ecdsa::SigningKey>),
}

fn fail<E>(_: E) -> SignError {
    SignError::Unsupported
}

/// 署名者の鍵と証明書の鎖（先頭が署名者本人）。鍵は落とすときに消える。
pub(super) struct Identity {
    key: Key,
    certs: Vec<Certificate>,
}

impl Identity {
    pub(super) fn load(p12: &[u8], password: &str, limits: &Limits) -> Result<Self, SignError> {
        if p12.len() > limits.max_p12_bytes {
            return Err(SignError::TooLarge(Limit::Input));
        }
        let store = KeyStore::from_pkcs12(p12, password, Pkcs12ImportPolicy::Strict)
            .map_err(|_| SignError::Certificate)?;
        let (_, chain) = store.private_key_chain().ok_or(SignError::Certificate)?;
        if chain.certs().len() > limits.max_signer_certs {
            return Err(SignError::TooLarge(Limit::Objects));
        }
        let certs = chain
            .certs()
            .iter()
            .map(|c| Certificate::from_der(c.as_der()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| SignError::Certificate)?;
        if certs.is_empty() {
            return Err(SignError::Certificate);
        }
        let der = Zeroizing::new(chain.key().as_der().to_vec());
        let oid = chain.key().oid();
        let key = if oid == OID_RSA {
            let k = rsa::PrivateKey::from_pkcs8_der(&der).map_err(|_| SignError::Certificate)?;
            Key::Rsa(Box::new(RsaSigningKey::new(k)))
        } else if oid == OID_EC {
            // P-256 以外の曲線はここで読めずに断る。
            let k = p256::ecdsa::SigningKey::from_pkcs8_der(&der)
                .map_err(|_| SignError::UnsupportedKey)?;
            Key::P256(Box::new(k))
        } else {
            return Err(SignError::UnsupportedKey);
        };
        Ok(Self { key, certs })
    }

    /// 署名者本人の証明書の主体（CN、無ければ O、無ければ空）と有効期間。鍵は含めない。
    pub(super) fn summary(&self) -> Result<super::CertSummary, SignError> {
        use x509_cert::ext::pkix::name::DirectoryString;
        let leaf = self
            .certs
            .first()
            .ok_or(SignError::Certificate)?
            .tbs_certificate();
        let text = |oid: ObjectIdentifier| {
            leaf.subject().iter().find_map(|a| {
                if a.oid != oid {
                    return None;
                }
                match a.value.decode_as::<DirectoryString>().ok()? {
                    DirectoryString::PrintableString(s) => Some(s.as_str().to_owned()),
                    DirectoryString::Utf8String(s) => Some(s),
                    DirectoryString::TeletexString(s) => Some(s.as_str().to_owned()),
                    DirectoryString::BmpString(s) => Some(s.to_string()),
                }
            })
        };
        let subject = text(ObjectIdentifier::new_unwrap("2.5.4.3"))
            .or_else(|| text(ObjectIdentifier::new_unwrap("2.5.4.10")))
            .unwrap_or_default();
        let day = |t: Time| {
            let d = t.to_date_time();
            super::CertDay {
                year: d.year(),
                month: d.month(),
                day: d.day(),
            }
        };
        let v = leaf.validity();
        Ok(super::CertSummary {
            subject,
            not_before: day(v.not_before),
            not_after: day(v.not_after),
        })
    }

    /// `digest`（ByteRange の SHA-256）に対する、証明書つきの CMS（DER）。
    pub(super) fn sign(&self, digest: &[u8], time: &SignTime) -> Result<Vec<u8>, SignError> {
        let leaf = self.certs.first().ok_or(SignError::Certificate)?;
        let sid = SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: leaf.tbs_certificate().issuer().clone(),
            serial_number: leaf.tbs_certificate().serial_number().clone(),
        });
        let digest_alg = AlgorithmIdentifierOwned {
            oid: ID_SHA256,
            parameters: None,
        };
        let content = EncapsulatedContentInfo {
            econtent_type: ID_DATA,
            econtent: None,
        };
        let dt = x509_cert::der::DateTime::new(
            time.year,
            time.month,
            time.day,
            time.hour,
            time.minute,
            time.second,
        )
        .map_err(|_| SignError::Invalid)?;
        let mut info = SignerInfoBuilder::new(sid, digest_alg.clone(), &content, Some(digest))
            .map_err(fail)?;
        let mut values = SetOfVec::<AttributeValue>::new();
        let time_der = Time::from(dt).to_der().map_err(fail)?;
        values
            .insert(AttributeValue::from_der(&time_der).map_err(fail)?)
            .map_err(fail)?;
        let attr = Attribute {
            oid: ID_SIGNING_TIME,
            values,
        };
        info.add_signed_attribute(attr).map_err(fail)?;
        let mut builder = SignedDataBuilder::new(&content);
        builder.add_digest_algorithm(digest_alg).map_err(fail)?;
        for c in &self.certs {
            builder
                .add_certificate(CertificateChoices::Certificate(c.clone()))
                .map_err(fail)?;
        }
        match &self.key {
            Key::Rsa(k) => builder.add_signer_info::<_, rsa::pkcs1v15::Signature>(info, k.as_ref()),
            Key::P256(k) => {
                builder.add_signer_info::<_, p256::ecdsa::DerSignature>(info, k.as_ref())
            }
        }
        .map_err(fail)?;
        builder.build().map_err(fail)?.to_der().map_err(fail)
    }
}
