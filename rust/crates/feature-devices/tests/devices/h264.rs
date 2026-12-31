use feature_devices::{AnnexBReader, avc_config};
use shared_protocol::devices::screen::{DecodedScreenFrame, SCREEN_TAG, avc_codec, decode_screen_frame};

const START: [u8; 4] = [0, 0, 0, 1];
const SPS: &[u8] = &[0x67, 0x42, 0xc0, 0x29, 0x8d, 0x68, 0x08, 0x41];
const PPS: &[u8] = &[0x68, 0xce, 0x01, 0xa8];
const SEI: &[u8] = &[0x06, 0x05, 0x06];

fn idr(tag: u8) -> Vec<u8> {
    vec![0x65, 0xb8, tag]
}

fn slice(tag: u8) -> Vec<u8> {
    vec![0x41, 0x9a, tag]
}

fn rest(tag: u8) -> Vec<u8> {
    vec![0x41, 0x1a, tag]
}

fn bytes(nals: &[&[u8]]) -> Vec<u8> {
    nals.iter().flat_map(|nal| [&START, *nal].concat()).collect()
}

#[derive(Default)]
struct Reading {
    reader: AnnexBReader,
    frames: Vec<String>,
}

impl Reading {
    fn push(&mut self, chunk: &[u8]) {
        let frames = self.reader.push(chunk);
        self.take(frames);
    }

    fn flush(&mut self) {
        let frames = self.reader.flush();
        self.take(frames);
    }

    fn take(&mut self, frames: Vec<Vec<u8>>) {
        for frame in frames {
            match decode_screen_frame(&frame) {
                None => self.frames.push("bad".into()),
                Some(DecodedScreenFrame::Config { codec, .. }) => self.frames.push(format!("config:{codec}")),
                Some(DecodedScreenFrame::Key { data }) => self.frames.push(format!("key:{}", tags(data))),
                Some(DecodedScreenFrame::Delta { data }) => self.frames.push(format!("delta:{}", tags(data))),
                Some(_) => {}
            }
        }
    }
}

fn tags(mut data: &[u8]) -> String {
    let mut found = Vec::new();
    while let Some((length, rest)) = data.split_first_chunk::<4>() {
        let (nal, next) = rest.split_at(u32::from_be_bytes(*length) as usize);
        found.push(nal.last().unwrap().to_string());
        data = next;
    }
    found.join("+")
}

#[test]
fn sps_pps_를_avcc_로_내고_그림_한_장은_다음_그림의_머리가_오면_낸다_마지막_그림은_조용해질_때_낸다() {
    let mut read = Reading::default();
    read.push(&bytes(&[SPS, PPS, &idr(1), &slice(2), &slice(3)]));
    assert_eq!(read.frames, ["config:avc1.42c029", "key:1", "delta:2"]);
    read.flush();
    assert_eq!(read.frames, ["config:avc1.42c029", "key:1", "delta:2", "delta:3"]);
    assert_eq!(read.reader.pictures, 3);
}

#[test]
fn 조각_경계가_시작_부호_nal_어디에_걸려도_같은_프레임이_나온다() {
    let stream = bytes(&[SPS, PPS, SEI, &idr(1), &slice(2), &rest(3), &slice(4)]);
    let mut whole = Reading::default();
    whole.push(&stream);
    whole.flush();
    for size in [1, 2, 3, 5, 7] {
        let mut split = Reading::default();
        for chunk in stream.chunks(size) {
            split.push(chunk);
        }
        split.flush();
        assert_eq!(split.frames, whole.frames);
    }
    assert_eq!(whole.frames, ["config:avc1.42c029", "key:6+1", "delta:2+3", "delta:4"]);
}

#[test]
fn 한_그림의_여러_조각과_앞의_sei_를_한_장으로_묶는다() {
    let mut read = Reading::default();
    read.push(&bytes(&[SPS, PPS, SEI, &idr(1), &[0x65, 0x38, 2], &slice(3)]));
    read.flush();
    assert_eq!(read.frames, ["config:avc1.42c029", "key:6+1+2", "delta:3"]);
}

#[test]
fn 같은_sps_pps_가_다시_오면_config_를_다시_내지_않는다() {
    let mut read = Reading::default();
    read.push(&bytes(&[SPS, PPS, &idr(1), SPS, PPS, &idr(2)]));
    read.flush();
    assert_eq!(read.frames, ["config:avc1.42c029", "key:1", "key:2"]);
}

#[test]
fn 첫_시작_부호_앞의_글은_머리_글로_모은다_셸이_찍은_pid() {
    let mut read = Reading::default();
    read.push(b"28604\n");
    read.push(&bytes(&[SPS, PPS, &idr(1)]));
    read.flush();
    assert_eq!(read.reader.preamble(), "28604\n");
    assert_eq!(read.frames, ["config:avc1.42c029", "key:1"]);
}

#[test]
fn flush_뒤에_그림의_나머지가_오면_잘린_것이라_다음_키프레임까지_델타를_버린다() {
    let mut read = Reading::default();
    read.push(&bytes(&[SPS, PPS, &idr(1), &slice(2)]));
    read.flush();
    read.push(&[vec![0x7f, 0x7f], bytes(&[&slice(3), &idr(4), &slice(5)])].concat());
    read.flush();
    assert_eq!(read.frames, ["config:avc1.42c029", "key:1", "delta:2", "key:4", "delta:5"]);
}

#[test]
fn config_전의_그림은_풀_수_없어_버린다() {
    let mut read = Reading::default();
    read.push(&bytes(&[&idr(1), SPS, PPS, &idr(2)]));
    read.flush();
    assert_eq!(read.frames, ["config:avc1.42c029", "key:2"]);
}

#[test]
fn 하이_프로파일_avcc_는_4_2_0_8비트_확장_칸을_붙인다() {
    let config = avc_config(&[0x67, 0x64, 0x00, 0x28, 0xac], PPS);
    assert_eq!(avc_codec(&config).as_deref(), Some("avc1.640028"));
    assert_eq!(config[config.len() - 4..], [0xfd, 0xf8, 0xf8, 0]);
    assert_eq!(avc_config(SPS, PPS).len(), 11 + SPS.len() + PPS.len());
    assert_eq!(SCREEN_TAG.png, 0x05);
}
