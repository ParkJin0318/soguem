use feature_devices::{GrpcFrameReader, ProtoMessage, ProtoWriter};
use serde_json::json;
use shared_protocol::devices::screen::{
    DecodedScreenFrame, SCREEN_TAG, ScreenInput, ScreenModifier, ScreenTouchPhase, avc_codec, decode_screen_frame, parse_screen_input, rgb_frame, rgb_to_rgba,
    screen_frame,
};

use crate::support::korean;

#[test]
fn 짓고_읽으면_같은_값이다_중첩_반복_글_음수() {
    let touch = |x: i64| ProtoWriter::new().varint(1, x).varint(2, 20).varint(4, 1);
    let bytes = ProtoWriter::new().message(1, touch(10)).message(1, touch(300)).varint(2, -1).string(5, "한글 text").finish();
    let message = ProtoMessage::decode(&bytes).unwrap();
    let touches: Vec<_> = message.messages(1).unwrap().iter().map(|entry| [entry.int(1), entry.int(2), entry.int(4)]).collect();
    assert_eq!(touches, [[10, 20, 1], [300, 20, 1]]);
    assert_eq!(message.int(2), -1);
    assert_eq!(message.string(5), "한글 text");
    assert_eq!(message.int(9), 0);
    assert_eq!(message.bytes(9).len(), 0);
}

#[test]
fn 필드_번호와_varint_를_규격대로_쓴다() {
    assert_eq!(ProtoWriter::new().varint(1, 2).varint(3, 540).finish(), [0x08, 0x02, 0x18, 0x9c, 0x04]);
}

#[test]
fn 잘린_메시지는_던진다() {
    korean();
    assert!(ProtoMessage::decode(&[0x22, 0x05, 0x01]).is_err());
}

#[test]
fn 조각이_틀_경계와_어긋나_와도_메시지를_온전히_떼어_낸다() {
    let frame = |payload: &[u8]| [&[0], &(payload.len() as u32).to_be_bytes()[..], payload].concat();
    let stream = [frame(&[1, 2, 3]), frame(&[]), frame(&[9, 8, 7, 6])].concat();
    let mut reader = GrpcFrameReader::new();
    let mut messages: Vec<Vec<u8>> = Vec::new();
    let mut offset = 0;
    for size in [1, 4, 2, 7, 100] {
        let chunk = &stream[offset.min(stream.len())..(offset + size).min(stream.len())];
        reader
            .push(chunk, |message| {
                messages.push(message.to_vec());
                Ok(())
            })
            .unwrap();
        offset += size;
    }
    assert_eq!(messages, [vec![1, 2, 3], vec![], vec![9, 8, 7, 6]]);
}

#[test]
fn rgb_프레임은_크기를_앞에_싣고_그대로_풀린다() {
    let pixels: Vec<u8> = (0..2 * 3 * 3).collect();
    let frame = rgb_frame(2, 3, &pixels);
    assert_eq!(decode_screen_frame(&frame), Some(DecodedScreenFrame::Rgb { width: 2, height: 3, pixels: &pixels }));
    assert_eq!(decode_screen_frame(&rgb_frame(3, 3, &pixels)), None);
}

#[test]
fn avcc_에서_webcodecs_코덱_이름을_짓는다() {
    let description = [0x01, 0x64, 0x00, 0x1f, 0xff, 0xe1];
    assert_eq!(avc_codec(&description).as_deref(), Some("avc1.64001f"));
    assert!(matches!(
        decode_screen_frame(&screen_frame(SCREEN_TAG.config, &description)),
        Some(DecodedScreenFrame::Config { codec, .. }) if codec == "avc1.64001f"
    ));
    assert_eq!(avc_codec(&[0x02, 0x64]), None);
    assert_eq!(decode_screen_frame(&screen_frame(SCREEN_TAG.delta, &[5])), Some(DecodedScreenFrame::Delta { data: &[5] }));
    assert_eq!(decode_screen_frame(&[0x7f, 1]), None);
}

#[test]
fn rgb_를_rgba_로_펼치고_맞는_버퍼는_다시_쓴다() {
    let first = rgb_to_rgba(&[1, 2, 3, 4, 5, 6], None);
    assert_eq!(first, [1, 2, 3, 255, 4, 5, 6, 255]);
    let place = first.as_ptr();
    let second = rgb_to_rgba(&[7, 8, 9, 1, 1, 1], Some(first));
    assert_eq!(second.as_ptr(), place);
    assert_eq!(second, [7, 8, 9, 255, 1, 1, 1, 255]);
}

#[test]
fn 입력은_모양을_검사한다_좌표는_0_1_모르는_버튼과_종류는_버린다() {
    let parse = |value: serde_json::Value| parse_screen_input(&value.to_string());
    assert_eq!(
        parse(json!({ "type": "touch", "phase": "down", "x": 0.5, "y": 0.25 })),
        Some(ScreenInput::Touch { phase: ScreenTouchPhase::Down, x: 0.5.into(), y: 0.25.into() })
    );
    assert_eq!(parse(json!({ "type": "touch", "phase": "down", "x": 1.5, "y": 0 })), None);
    assert_eq!(parse(json!({ "type": "button", "button": "siri" })), None);
    assert_eq!(
        parse(json!({ "type": "key", "key": "a", "code": "KeyA", "modifiers": ["shift"] })),
        Some(ScreenInput::Key { key: "a".into(), code: "KeyA".into(), modifiers: vec![ScreenModifier::Shift] })
    );
    assert_eq!(parse_screen_input("{"), None);
    assert_eq!(parse(json!({ "type": "eval", "code": "x" })), None);
}
