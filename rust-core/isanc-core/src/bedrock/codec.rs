use anyhow::{bail, Result};
use uuid::Uuid;

pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn rest(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        if self.pos + n > self.buf.len() {
            bail!("EOF skipping {} bytes at {}/{}", n, self.pos, self.buf.len());
        }
        self.pos += n;
        Ok(())
    }

    pub fn read_u8(&mut self) -> Result<u8> {
        if self.pos >= self.buf.len() { bail!("EOF u8"); }
        let v = self.buf[self.pos];
        self.pos += 1;
        Ok(v)
    }

    pub fn read_bool(&mut self) -> Result<bool> {
        Ok(self.read_u8()? != 0)
    }

    pub fn read_bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.pos + n > self.buf.len() { bail!("EOF bytes({})", n); }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn read_u16_le(&mut self) -> Result<u16> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_i16_le(&mut self) -> Result<i16> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_i32_le(&mut self) -> Result<i32> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_i32_be(&mut self) -> Result<i32> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u32_le(&mut self) -> Result<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64_le(&mut self) -> Result<u64> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_le_bytes(b.try_into().unwrap()))
    }

    pub fn read_i64_le(&mut self) -> Result<i64> {
        let b = self.read_bytes(8)?;
        Ok(i64::from_le_bytes(b.try_into().unwrap()))
    }

    pub fn read_f32_le(&mut self) -> Result<f32> {
        let b = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_var_u32(&mut self) -> Result<u32> {
        let mut res = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.read_u8()?;
            res |= ((b & 0x7f) as u32) << shift;
            if (b & 0x80) == 0 {
                return Ok(res);
            }
        }
        bail!("VarU32 overflow")
    }

    pub fn read_var_u64(&mut self) -> Result<u64> {
        let mut res = 0u64;
        for shift in (0..70).step_by(7) {
            let b = self.read_u8()?;
            res |= ((b & 0x7f) as u64) << shift;
            if (b & 0x80) == 0 {
                return Ok(res);
            }
        }
        bail!("VarU64 overflow")
    }

    pub fn read_zigzag32(&mut self) -> Result<i32> {
        let v = self.read_var_u32()?;
        Ok(((v >> 1) as i32) ^ -((v & 1) as i32))
    }

    pub fn read_zigzag64(&mut self) -> Result<i64> {
        let v = self.read_var_u64()?;
        Ok(((v >> 1) as i64) ^ -((v & 1) as i64))
    }

    pub fn read_string(&mut self) -> Result<String> {
        let len = self.read_var_u32()? as usize;
        if len > 16 * 1024 * 1024 { bail!("String terlalu besar ({len})"); }
        let b = self.read_bytes(len)?;
        Ok(String::from_utf8_lossy(b).into_owned())
    }

    pub fn read_byte_array(&mut self) -> Result<&'a [u8]> {
        let len = self.read_var_u32()? as usize;
        if len > 32 * 1024 * 1024 { bail!("ByteArray terlalu besar ({len})"); }
        self.read_bytes(len)
    }

    pub fn read_vec3f(&mut self) -> Result<[f32; 3]> {
        Ok([self.read_f32_le()?, self.read_f32_le()?, self.read_f32_le()?])
    }

    pub fn read_vec2f(&mut self) -> Result<[f32; 2]> {
        Ok([self.read_f32_le()?, self.read_f32_le()?])
    }

    pub fn read_block_coords(&mut self) -> Result<[i32; 3]> {
        Ok([self.read_zigzag32()?, self.read_zigzag32()?, self.read_zigzag32()?])
    }

    /// Bedrock UUID wire format: two little-endian u64s (most-sig u64 LE, least-sig u64 LE).
    pub fn read_uuid(&mut self) -> Result<Uuid> {
        let msb = self.read_u64_le()?;
        let lsb = self.read_u64_le()?;
        let mut bytes = [0u8; 16];
        bytes[0..8].copy_from_slice(&msb.to_be_bytes());
        bytes[8..16].copy_from_slice(&lsb.to_be_bytes());
        Ok(Uuid::from_bytes(bytes))
    }
}

pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self { buf: Vec::with_capacity(64) }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self { buf: Vec::with_capacity(cap) }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    pub fn write_u8(&mut self, v: u8) { self.buf.push(v); }
    pub fn write_bool(&mut self, v: bool) { self.buf.push(if v { 1 } else { 0 }); }
    pub fn write_bytes(&mut self, b: &[u8]) { self.buf.extend_from_slice(b); }
    pub fn write_u16_le(&mut self, v: u16) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub fn write_i16_le(&mut self, v: i16) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub fn write_i32_le(&mut self, v: i32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub fn write_i32_be(&mut self, v: i32) { self.buf.extend_from_slice(&v.to_be_bytes()); }
    pub fn write_u32_le(&mut self, v: u32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub fn write_u64_le(&mut self, v: u64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub fn write_i64_le(&mut self, v: i64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub fn write_f32_le(&mut self, v: f32) { self.buf.extend_from_slice(&v.to_le_bytes()); }

    pub fn write_var_u32(&mut self, mut v: u32) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 { b |= 0x80; }
            self.buf.push(b);
            if v == 0 { break; }
        }
    }

    pub fn write_var_u64(&mut self, mut v: u64) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 { b |= 0x80; }
            self.buf.push(b);
            if v == 0 { break; }
        }
    }

    pub fn write_zigzag32(&mut self, v: i32) {
        let u = ((v << 1) ^ (v >> 31)) as u32;
        self.write_var_u32(u);
    }

    pub fn write_zigzag64(&mut self, v: i64) {
        let u = ((v << 1) ^ (v >> 63)) as u64;
        self.write_var_u64(u);
    }

    pub fn write_string(&mut self, s: &str) {
        let b = s.as_bytes();
        self.write_var_u32(b.len() as u32);
        self.write_bytes(b);
    }

    pub fn write_little_string(&mut self, s: &str) {
        let b = s.as_bytes();
        self.write_u32_le(b.len() as u32);
        self.write_bytes(b);
    }

    pub fn write_byte_array(&mut self, b: &[u8]) {
        self.write_var_u32(b.len() as u32);
        self.write_bytes(b);
    }

    pub fn write_vec3f(&mut self, v: [f32; 3]) {
        self.write_f32_le(v[0]);
        self.write_f32_le(v[1]);
        self.write_f32_le(v[2]);
    }

    pub fn write_vec2f(&mut self, v: [f32; 2]) {
        self.write_f32_le(v[0]);
        self.write_f32_le(v[1]);
    }

    pub fn write_uuid(&mut self, u: &Uuid) {
        let b = u.as_bytes();
        let msb = u64::from_be_bytes(b[0..8].try_into().unwrap());
        let lsb = u64::from_be_bytes(b[8..16].try_into().unwrap());
        self.write_u64_le(msb);
        self.write_u64_le(lsb);
    }
}

/// Frame one or more raw Bedrock packets (`[packet_id_varint + body]`) into a single uncompressed batch payload.
pub fn encode_batch_packets(packets: &[Vec<u8>]) -> Vec<u8> {
    let mut w = Writer::with_capacity(packets.iter().map(|p| p.len() + 5).sum());
    for pkt in packets {
        w.write_var_u32(pkt.len() as u32);
        w.write_bytes(pkt);
    }
    w.into_bytes()
}

/// Split an uncompressed Bedrock batch into individual `(packet_id, body_slice)` packets.
pub fn decode_batch_packets(batch: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    let mut r = Reader::new(batch);
    while r.remaining() > 0 {
        let Ok(len) = r.read_var_u32() else { break };
        let Ok(pkt) = r.read_bytes(len as usize) else { break };
        let mut pr = Reader::new(pkt);
        let Ok(hdr) = pr.read_var_u32() else { continue };
        let pkt_id = hdr & 0x3ff; // lower 10 bits = packet id
        out.push((pkt_id, pr.rest()));
    }
    out
}

/// Prefix a packet body with its Bedrock packet ID header.
pub fn wrap_packet(packet_id: u32, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::with_capacity(body.len() + 4);
    w.write_var_u32(packet_id & 0x3ff);
    w.write_bytes(body);
    w.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_zigzag_uuid_and_batch_roundtrip() {
        let u = Uuid::new_v4();
        let mut w = Writer::new();
        w.write_var_u32(300_123);
        w.write_zigzag32(-12345);
        w.write_zigzag64(-987_654_321_000);
        w.write_string("hello bedrock");
        w.write_uuid(&u);
        let bytes = w.into_bytes();

        let mut r = Reader::new(&bytes);
        assert_eq!(r.read_var_u32().unwrap(), 300_123);
        assert_eq!(r.read_zigzag32().unwrap(), -12345);
        assert_eq!(r.read_zigzag64().unwrap(), -987_654_321_000);
        assert_eq!(r.read_string().unwrap(), "hello bedrock");
        assert_eq!(r.read_uuid().unwrap(), u);

        let batch = encode_batch_packets(&[wrap_packet(144, b"abc"), wrap_packet(9, b"xyz")]);
        let dec = decode_batch_packets(&batch);
        assert_eq!(dec.len(), 2);
        assert_eq!(dec[0], (144, &b"abc"[..]));
        assert_eq!(dec[1], (9, &b"xyz"[..]));
    }
}
