"""署名の検証テストの見本を作る（自作の証明書。鍵は残さない）。
使い方: pip install pyhanko cryptography; python3 make.py  （このフォルダに書き出す）"""
import asyncio, datetime as dt, io, pathlib
from asn1crypto import keys, x509 as a_x509
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, rsa
from cryptography.x509.name import _ASN1Type
from cryptography.x509.oid import NameOID, ExtendedKeyUsageOID
from pyhanko.pdf_utils.incremental_writer import IncrementalPdfFileWriter
from pyhanko.pdf_utils.writer import PdfFileWriter
from pyhanko.pdf_utils import generic
from pyhanko.sign import signers, fields
from pyhanko.sign.timestamps import DummyTimeStamper
from pyhanko_certvalidator.registry import SimpleCertificateStore

HERE = pathlib.Path(__file__).parent

def identity(cn, key, stamp=False, cn_type=_ASN1Type.UTF8String):
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, cn, _type=cn_type)])
    now = dt.datetime(2026, 1, 1, tzinfo=dt.timezone.utc)
    b = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
         .serial_number(1000).not_valid_before(now).not_valid_after(now + dt.timedelta(days=3650)))
    if stamp:
        b = b.add_extension(x509.ExtendedKeyUsage([ExtendedKeyUsageOID.TIME_STAMPING]), critical=True)
    cert = b.sign(key, hashes.SHA256())
    der = cert.public_bytes(serialization.Encoding.DER)
    pk = key.private_bytes(serialization.Encoding.DER, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
    return a_x509.Certificate.load(der), keys.PrivateKeyInfo.load(pk)

def signer(cn, key, **kw):
    pss = kw.pop("pss", False)
    cert, pk = identity(cn, key, **kw)
    return signers.SimpleSigner(signing_cert=cert, signing_key=pk, cert_registry=SimpleCertificateStore(), prefer_pss=pss)

def blank():
    w = PdfFileWriter()
    page = generic.DictionaryObject({
        generic.NameObject("/Type"): generic.NameObject("/Page"),
        generic.NameObject("/MediaBox"): generic.ArrayObject([generic.NumberObject(v) for v in (0, 0, 200, 200)]),
    })
    w.insert_page(page)
    out = io.BytesIO(); w.write(out); return out.getvalue()

def sign(data, s, md, field="Sig1", stamper=None, **meta):
    w = IncrementalPdfFileWriter(io.BytesIO(data))
    m = signers.PdfSignatureMetadata(field_name=field, md_algorithm=md, **meta)
    return signers.sign_pdf(w, m, signer=s, bytes_reserved=8192).getvalue()

def rsa_key(): return rsa.generate_private_key(public_exponent=65537, key_size=2048)

base = blank()
out = {
    "rsa-sha1": sign(base, signer("Test Sha1", rsa_key()), "sha1"),
    "rsa-pss-sha512": sign(base, signer("Test Pss", rsa_key(), pss=True), "sha512"),
    "p384-sha384": sign(base, signer("Test P384", ec.generate_private_key(ec.SECP384R1())), "sha384"),
    "bmp-name": sign(base, signer("テスト 太郎", rsa_key(), cn_type=_ASN1Type.BMPString), "sha256"),
}
ts_cert, ts_key = identity("Test TSA", rsa_key(), stamp=True)
tsa = DummyTimeStamper(tsa_cert=ts_cert, tsa_key=ts_key)
signed = sign(base, signer("Test Lta", rsa_key()), "sha256", subfilter=fields.SigSeedSubFilter.PADES)
w = IncrementalPdfFileWriter(io.BytesIO(signed))
from pyhanko.sign.signers.pdf_signer import PdfTimeStamper
out["doc-timestamp"] = PdfTimeStamper(tsa).timestamp_pdf(w, "sha256", bytes_reserved=8192).getvalue()
for name, data in out.items():
    (HERE / f"{name}.pdf").write_bytes(data)
    print(name, len(data))
