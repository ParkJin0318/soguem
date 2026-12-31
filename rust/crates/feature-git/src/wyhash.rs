const SECRET: [u64; 4] = [0xa076_1d64_78bd_642f, 0xe703_7ed1_a0b4_28db, 0x8ebc_6af0_9c88_c6e3, 0x5899_65cc_7537_4cc3];

fn wide(left: u64, right: u64) -> (u64, u64) {
    let product = u128::from(left) * u128::from(right);
    (product as u64, (product >> 64) as u64)
}

fn mix(left: u64, right: u64) -> u64 {
    let (low, high) = wide(left, right);
    low ^ high
}

fn read8(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
}

fn read4(bytes: &[u8], at: usize) -> u64 {
    u64::from(u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes")))
}

pub fn wyhash(input: &[u8]) -> u64 {
    let length = input.len();
    let start = mix(SECRET[0], SECRET[1]);
    let mut state = [start; 3];
    let (left, right) = if length <= 16 {
        short_key(input)
    } else {
        let mut at = 0;
        if length >= 48 {
            while at + 48 < length {
                for lane in 0..3 {
                    let first = read8(input, at + 16 * lane);
                    let second = read8(input, at + 16 * lane + 8);
                    state[lane] = mix(first ^ SECRET[lane + 1], second ^ state[lane]);
                }
                at += 48;
            }
            state[0] ^= state[1] ^ state[2];
        }
        let rest = &input[at..];
        let mut step = 0;
        while step + 16 < rest.len() {
            state[0] = mix(read8(rest, step) ^ SECRET[1], read8(rest, step + 8) ^ state[0]);
            step += 16;
        }
        (read8(input, length - 16), read8(input, length - 8))
    };
    let (low, high) = wide(left ^ SECRET[1], right ^ state[0]);
    mix(low ^ SECRET[0] ^ length as u64, high ^ SECRET[1])
}

fn short_key(input: &[u8]) -> (u64, u64) {
    let length = input.len();
    if length >= 4 {
        let end = length - 4;
        let quarter = (length >> 3) << 2;
        ((read4(input, 0) << 32) | read4(input, quarter), (read4(input, end) << 32) | read4(input, end - quarter))
    } else if length > 0 {
        ((u64::from(input[0]) << 16) | (u64::from(input[length >> 1]) << 8) | u64::from(input[length - 1]), 0)
    } else {
        (0, 0)
    }
}

pub fn hash_text(text: &str) -> String {
    let mut value = wyhash(text.as_bytes());
    let mut digits = Vec::new();
    loop {
        digits.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(value % 36) as usize]);
        value /= 36;
        if value == 0 {
            break;
        }
    }
    digits.reverse();
    String::from_utf8(digits).expect("ascii digits")
}
