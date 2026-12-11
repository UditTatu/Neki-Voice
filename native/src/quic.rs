use aes::{
   Aes128,
   cipher::{
      BlockEncrypt,
      KeyInit,
      generic_array::GenericArray,
   },
};
use aes_gcm::{
   Aes128Gcm,
   Nonce,
   aead::{
      Aead,
      Payload,
   },
};
use hmac::{
   Hmac,
   Mac,
};
use sha2::Sha256;

pub const DATAGRAM_LEN: usize = 1200;
const PN_LEN: usize = 4;
const DCID_LEN: usize = 8;
const QUIC_V1_SALT: [u8; 20] = [
   0x38, 0x76, 0x2c, 0xf7, 0xf5, 0x59, 0x34, 0xb3, 0x4d, 0x17, 0x9a, 0xe6, 0xa4, 0xc8, 0x0c, 0xad, 0xcc, 0xbb,
   0x7f, 0x0a,
];

fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
   let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("hmac takes any key length");
   mac.update(data);
   mac.finalize().into_bytes().into()
}

fn expand_label(secret: &[u8; 32], label: &str, length: usize) -> Vec<u8> {
   let mut info = Vec::with_capacity(32);
   info.extend_from_slice(&(length as u16).to_be_bytes());
   info.push((6 + label.len()) as u8);
   info.extend_from_slice(b"tls13 ");
   info.extend_from_slice(label.as_bytes());
   info.push(0);
   info.push(1);
   hmac(secret, &info)[..length].to_vec()
}

fn varint(out: &mut Vec<u8>, n: u32) {
   if n < 0x40 {
      out.push(n as u8);
   } else if n < 0x4000 {
      out.extend_from_slice(&(0x4000 | n as u16).to_be_bytes());
   } else {
      out.extend_from_slice(&(0x8000_0000 | n).to_be_bytes());
   }
}

fn with_len(out: &mut Vec<u8>, width: usize, body: impl FnOnce(&mut Vec<u8>)) {
   let at = out.len();
   out.resize(at + width, 0);
   body(out);
   let n = out.len() - at - width;
   for i in 0..width {
      out[at + i] = (n >> (8 * (width - 1 - i))) as u8;
   }
}

fn extension(out: &mut Vec<u8>, kind: u16, body: impl FnOnce(&mut Vec<u8>)) {
   out.extend_from_slice(&kind.to_be_bytes());
   with_len(out, 2, body);
}

fn param(out: &mut Vec<u8>, id: u32, value: Option<u32>) {
   varint(out, id);
   match value {
      None => varint(out, 0),
      Some(value) => {
         let mut v = Vec::new();
         varint(&mut v, value);
         varint(out, v.len() as u32);
         out.extend_from_slice(&v);
      },
   }
}

fn client_hello(host: &str, random: &mut impl FnMut(&mut [u8])) -> Vec<u8> {
   let mut out = vec![1];
   with_len(&mut out, 3, |b| {
      b.extend_from_slice(&[0x03, 0x03]);
      let mut rnd = [0u8; 32];
      random(&mut rnd);
      b.extend_from_slice(&rnd);
      b.push(0);
      with_len(b, 2, |b| {
         for suite in [0x1301u16, 0x1302, 0x1303] {
            b.extend_from_slice(&suite.to_be_bytes());
         }
      });
      b.extend_from_slice(&[1, 0]);
      with_len(b, 2, |b| {
         extension(b, 0x0000, |b| {
            with_len(b, 2, |b| {
               b.push(0);
               with_len(b, 2, |b| b.extend_from_slice(host.as_bytes()));
            });
         });
         extension(b, 0x000a, |b| {
            with_len(b, 2, |b| {
               for group in [0x001du16, 0x0017, 0x0018] {
                  b.extend_from_slice(&group.to_be_bytes());
               }
            });
         });
         extension(b, 0x000d, |b| {
            with_len(b, 2, |b| {
               for sig in [0x0403u16, 0x0804, 0x0401, 0x0503, 0x0805, 0x0501] {
                  b.extend_from_slice(&sig.to_be_bytes());
               }
            });
         });
         extension(b, 0x0010, |b| {
            with_len(b, 2, |b| with_len(b, 1, |b| b.extend_from_slice(b"h3")));
         });
         extension(b, 0x002b, |b| with_len(b, 1, |b| b.extend_from_slice(&[0x03, 0x04])));
         extension(b, 0x002d, |b| with_len(b, 1, |b| b.push(1)));
         extension(b, 0x0033, |b| {
            with_len(b, 2, |b| {
               b.extend_from_slice(&0x001du16.to_be_bytes());
               with_len(b, 2, |b| {
                  let mut key = [0u8; 32];
                  random(&mut key);
                  b.extend_from_slice(&key);
               });
            });
         });
         extension(b, 0x0039, |b| {
            param(b, 0x01, Some(30000));
            param(b, 0x03, Some(1472));
            param(b, 0x04, Some(15_728_640));
            param(b, 0x05, Some(6_291_456));
            param(b, 0x06, Some(6_291_456));
            param(b, 0x07, Some(6_291_456));
            param(b, 0x08, Some(100));
            param(b, 0x09, Some(100));
            param(b, 0x0f, None);
         });
      });
   });
   out
}

pub fn initial(host: &str, random: &mut impl FnMut(&mut [u8])) -> Option<Vec<u8>> {
   if host.is_empty() || host.len() > 255 {
      return None;
   }
   let mut dcid = [0u8; DCID_LEN];
   random(&mut dcid);
   let initial_secret = hmac(&QUIC_V1_SALT, &dcid);
   let client: [u8; 32] = expand_label(&initial_secret, "client in", 32).try_into().ok()?;
   let key = expand_label(&client, "quic key", 16);
   let iv = expand_label(&client, "quic iv", 12);
   let hp = expand_label(&client, "quic hp", 16);

   let header_len = 1 + 4 + 1 + DCID_LEN + 1 + 1 + 2 + PN_LEN;
   let payload_len = DATAGRAM_LEN - header_len - 16;

   let hello = client_hello(host, random);
   let mut payload = vec![0x06];
   varint(&mut payload, 0);
   varint(&mut payload, hello.len() as u32);
   payload.extend_from_slice(&hello);
   if payload.len() > payload_len {
      return None;
   }
   payload.resize(payload_len, 0);

   let mut packet = Vec::with_capacity(DATAGRAM_LEN);
   packet.push(0xc0 | (PN_LEN as u8 - 1));
   packet.extend_from_slice(&[0, 0, 0, 1]);
   packet.push(DCID_LEN as u8);
   packet.extend_from_slice(&dcid);
   packet.push(0);
   packet.push(0);
   packet.extend_from_slice(&(0x4000 | (PN_LEN + payload_len + 16) as u16).to_be_bytes());
   packet.extend_from_slice(&[0; PN_LEN]);

   let sealed = Aes128Gcm::new_from_slice(&key)
      .ok()?
      .encrypt(Nonce::from_slice(&iv), Payload {
         msg: &payload,
         aad: &packet,
      })
      .ok()?;
   packet.extend_from_slice(&sealed);

   let mut mask = GenericArray::clone_from_slice(&sealed[..16]);
   Aes128::new_from_slice(&hp).ok()?.encrypt_block(&mut mask);
   packet[0] ^= mask[0] & 0x0f;
   for i in 0..PN_LEN {
      packet[header_len - PN_LEN + i] ^= mask[1 + i];
   }
   Some(packet)
}

