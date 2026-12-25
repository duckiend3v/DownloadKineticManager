import { generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { Buffer } from 'node:buffer';

function derLength(length) {
  if (length < 0x80) return Buffer.from([length]);
  const bytes = [];
  let n = length;
  while (n > 0) {
    bytes.unshift(n & 0xff);
    n >>>= 8;
  }
  return Buffer.from([0x80 | bytes.length, ...bytes]);
}

function derNode(tag, content) {
  const payload = Buffer.isBuffer(content) ? content : Buffer.concat(content);
  return Buffer.concat([Buffer.from([tag]), derLength(payload.length), payload]);
}

function derSeq(items) {
  return derNode(0x30, items);
}

function derSet(items) {
  return derNode(0x31, items);
}

function derInteger(bytes) {
  const buf = Buffer.isBuffer(bytes) ? bytes : Buffer.from(bytes);
  let start = 0;
  while (start < buf.length - 1 && buf[start] === 0 && (buf[start + 1] & 0x80) === 0) {
    start++;
  }
  const trimmed = buf.subarray(start);
  if (trimmed[0] & 0x80) {
    return derNode(0x02, Buffer.concat([Buffer.from([0x00]), trimmed]));
  }
  return derNode(0x02, trimmed);
}

function derSmallInt(value) {
  return derInteger(Buffer.from([value]));
}

function derOid(oid) {
  const parts = oid.split('.').map(Number);
  const out = [parts[0] * 40 + parts[1]];
  for (let i = 2; i < parts.length; i++) {
    let v = parts[i];
    const encoded = [v & 0x7f];
    v >>>= 7;
    while (v > 0) {
      encoded.unshift((v & 0x7f) | 0x80);
      v >>>= 7;
    }
    out.push(...encoded);
  }
  return derNode(0x06, Buffer.from(out));
}

function derUtf8(text) {
  return derNode(0x0c, Buffer.from(text, 'utf8'));
}

function derOctetString(content) {
  return derNode(0x04, content);
}

function derBitString(content) {
  const payload = Buffer.isBuffer(content) ? content : Buffer.from(content);
  return derNode(0x03, Buffer.concat([Buffer.from([0x00]), payload]));
}

function derBool(value) {
  return derNode(0x01, Buffer.from([value ? 0xff : 0x00]));
}

function derTime(date) {
  const pad = (n) => String(n).padStart(2, '0');
  const year = date.getUTCFullYear();
  const rest =
    pad(date.getUTCMonth() + 1) +
    pad(date.getUTCDate()) +
    pad(date.getUTCHours()) +
    pad(date.getUTCMinutes()) +
    pad(date.getUTCSeconds()) +
    'Z';
  // RFC 5280: UTCTime for 1950..=2049, GeneralizedTime otherwise.
  if (year >= 1950 && year <= 2049) {
    return derNode(0x17, Buffer.from(pad(year % 100) + rest, 'ascii'));
  }
  return derNode(0x18, Buffer.from(String(year).padStart(4, '0') + rest, 'ascii'));
}

function derExplicit(tagNum, content) {
  return derNode(0xa0 | tagNum, content);
}

function derNameCn(commonName) {
  // CN OID: 2.5.4.3
  return derSeq([derSet([derSeq([derOid('2.5.4.3'), derUtf8(commonName)])])]);
}

function derExtension(oid, critical, valueDer) {
  const parts = [derOid(oid)];
  if (critical) parts.push(derBool(true));
  parts.push(derOctetString(valueDer));
  return derSeq(parts);
}

function randomSerial() {
  const buf = randomBytes(16);
  buf[0] &= 0x7f;
  if (buf[0] === 0) buf[0] = 1;
  return buf;
}

function pemEncode(label, der) {
  const b64 = der.toString('base64');
  const lines = [];
  for (let i = 0; i < b64.length; i += 64) {
    lines.push(b64.slice(i, i + 64));
  }
  return `-----BEGIN ${label}-----\n${lines.join('\n')}\n-----END ${label}-----\n`;
}

// ECDSA with SHA-256: 1.2.840.10045.4.3.2
const SIG_ALG_ECDSA_SHA256 = derSeq([derOid('1.2.840.10045.4.3.2')]);

function signCert({
  serial,
  issuerCn,
  subjectCn,
  notBefore,
  notAfter,
  spkiDer,
  extensions,
  signingKey,
}) {
  const tbs = derSeq([
    derExplicit(0, derSmallInt(2)), // v3
    derInteger(serial),
    SIG_ALG_ECDSA_SHA256,
    derNameCn(issuerCn),
    derSeq([derTime(notBefore), derTime(notAfter)]),
    derNameCn(subjectCn),
    spkiDer,
    derExplicit(3, derSeq(extensions)),
  ]);
  const signature = sign('sha256', tbs, signingKey);
  const certDer = derSeq([tbs, SIG_ALG_ECDSA_SHA256, derBitString(signature)]);
  return certDer;
}

/**
 * Generates an ephemeral ECDSA P-256 Root CA and a signed leaf certificate
 * for 127.0.0.1 / localhost suitable for rustls-webpki TLS + HTTP/2 tests.
 */
export function generateLocalTlsMaterial() {
  const now = Date.now();
  const notBefore = new Date(now - 5 * 60 * 1000);
  const notAfter = new Date(now + 24 * 60 * 60 * 1000);

  const caKeys = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
  const leafKeys = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });

  const caSpki = caKeys.publicKey.export({ type: 'spki', format: 'der' });
  const leafSpki = leafKeys.publicKey.export({ type: 'spki', format: 'der' });

  // BasicConstraints (2.5.29.19): CA=true
  const caBasicConstraints = derExtension('2.5.29.19', true, derSeq([derBool(true)]));
  // KeyUsage (2.5.29.15): keyCertSign (bit 5) | cRLSign (bit 6) => 0x06, unused bits 1
  const caKeyUsage = derExtension('2.5.29.15', true, derNode(0x03, Buffer.from([0x01, 0x06])));

  const caCertDer = signCert({
    serial: randomSerial(),
    issuerCn: 'VelocityDM Benchmark CA',
    subjectCn: 'VelocityDM Benchmark CA',
    notBefore,
    notAfter,
    spkiDer: caSpki,
    extensions: [caBasicConstraints, caKeyUsage],
    signingKey: caKeys.privateKey,
  });

  // BasicConstraints: CA=false
  const leafBasicConstraints = derExtension('2.5.29.19', true, derSeq([]));
  // KeyUsage: digitalSignature (bit 0) => 0x80, unused bits 7
  const leafKeyUsage = derExtension('2.5.29.15', true, derNode(0x03, Buffer.from([0x07, 0x80])));
  // ExtendedKeyUsage (2.5.29.37): serverAuth (1.3.6.1.5.5.7.3.1)
  const leafEku = derExtension('2.5.29.37', false, derSeq([derOid('1.3.6.1.5.5.7.3.1')]));
  // SubjectAltName (2.5.29.17): IP 127.0.0.1 (0x87), DNS localhost (0x82)
  const leafSan = derExtension(
    '2.5.29.17',
    false,
    derSeq([
      derNode(0x87, Buffer.from([127, 0, 0, 1])),
      derNode(0x82, Buffer.from('localhost', 'ascii')),
    ]),
  );

  const leafCertDer = signCert({
    serial: randomSerial(),
    issuerCn: 'VelocityDM Benchmark CA',
    subjectCn: '127.0.0.1',
    notBefore,
    notAfter,
    spkiDer: leafSpki,
    extensions: [leafBasicConstraints, leafKeyUsage, leafEku, leafSan],
    signingKey: caKeys.privateKey,
  });

  return {
    caCertPem: pemEncode('CERTIFICATE', caCertDer),
    serverCertPem: pemEncode('CERTIFICATE', leafCertDer),
    serverKeyPem: leafKeys.privateKey.export({ type: 'pkcs8', format: 'pem' }),
  };
}
