import { describe, expect, test } from "bun:test";
import { describeHierarchy, parseDiscovery, toolToTouch, visibleArea } from "../android.ts";
import { ProtoMessage, ProtoWriter } from "../protobuf.ts";
import { describeAccessibility, parseMainDisplay } from "../ios.ts";
import { toolDivisor } from "../backend.ts";
import { parseAdbDevices, parseDisplayInfo, parseGetprop, pngSize } from "../adb.ts";
import { videoSize } from "../adb-screen.ts";
import { blockedReason, inputTextArgument, physicalView } from "../android-physical.ts";

describe("Android", () => {
  const DISCOVERY = [
    "emulator.build=14472402", "avd.id=Pixel_9a", "port.serial=5554", "port.adb=5555", "avd.name=Pixel 9a",
    "grpc.jwks=/tmp/avd/44197/jwks/aa", "grpc.token=secret", "grpc.jwk_active=/tmp/avd/44197/jwks/aa/active.jwk", "grpc.port=8554",
  ].join("\n");

  test("discovery 파일에서 AVD·시리얼·gRPC 인증을 읽는다", () => {
    expect(parseDiscovery(DISCOVERY, 44197)).toEqual({
      pid: 44197, avd: "Pixel_9a", serial: "emulator-5554",
      auth: { port: 8554, token: "secret", jwks: "/tmp/avd/44197/jwks/aa", jwkActive: "/tmp/avd/44197/jwks/aa/active.jwk" },
    });
    expect(parseDiscovery(DISCOVERY.replace("grpc.token=secret\n", ""), 1)?.auth.token).toBeUndefined();
    expect(parseDiscovery("avd.id=x", 1)).toBeUndefined();
  });

  test("uiautomator 덤프에서 글·설명·누를 수 있는 id 가 있는 요소만 도구 좌표로 적는다", () => {
    const xml = [
      `<node index="0" text="" resource-id="" class="android.widget.FrameLayout" content-desc="" clickable="false" bounds="[0,0][1080,2424]">`,
      `<node index="1" text="名刺 &amp; 検索" resource-id="app:id/title" class="android.widget.TextView" content-desc="" clickable="false" bounds="[100,200][500,260]"/>`,
      `<node index="2" text="" resource-id="app:id/add" class="android.widget.ImageButton" content-desc="" clickable="true" bounds="[900,2200][1040,2340]"/>`,
      `</node>`,
    ].join("");
    expect(describeHierarchy(xml, 2).split("\n")).toEqual([
      `- TextView "名刺 & 検索" id=app:id/title center=(150, 115) frame=50,100 200×30`,
      `- ImageButton id=app:id/add (clickable) center=(485, 1135) frame=450,1100 70×70`,
    ]);
  });

  test("도구 좌표는 긴 변이 1568 이하가 되게 정수로 나눈다", () => {
    expect(toolDivisor(1080, 2424)).toBe(2);
    expect(toolDivisor(402, 874)).toBe(1);
    expect(toolDivisor(1440, 3120)).toBe(2);
  });

  const FOLD_CONFIG = { width: 2076, height: 2152 };
  const format = (folded?: { width: number; height: number }) => {
    const writer = new ProtoWriter().varint(1, 2).varint(3, 267).varint(4, 600);
    if (folded !== undefined) writer.message(7, new ProtoWriter().varint(1, folded.width).varint(2, folded.height));
    return ProtoMessage.decode(writer.finish());
  };

  test("보이는 화면은 접힌 폴더블이면 프레임에 실린 바깥 화면이고, 아니면 AVD 설정의 화면이다", () => {
    expect(visibleArea(format({ width: 1080, height: 2424 }), FOLD_CONFIG)).toEqual({ width: 1080, height: 2424 });
    expect(visibleArea(format(), FOLD_CONFIG)).toEqual(FOLD_CONFIG);
    expect(visibleArea(format({ width: 0, height: 0 }), FOLD_CONFIG)).toEqual(FOLD_CONFIG);
  });

  test("도구 좌표는 보이는 화면의 것이고 터치는 설정의 화면 크기로 보낸다 — 접힌 화면의 오른쪽 아래 끝이 설정 화면의 끝이다", () => {
    const folded = { area: { width: 1080, height: 2424 }, divisor: 2 };
    expect(toolToTouch({ x: 540, y: 1212 }, folded, FOLD_CONFIG)).toEqual({ x: 2076, y: 2152 });
    expect(toolToTouch({ x: 270, y: 606 }, folded, FOLD_CONFIG)).toEqual({ x: 1038, y: 1076 });
    const open = { area: FOLD_CONFIG, divisor: 2 };
    expect(toolToTouch({ x: 100, y: 200 }, open, FOLD_CONFIG)).toEqual({ x: 200, y: 400 });
  });
});

describe("iOS", () => {
  test("simctl io enumerate 에서 주 화면의 픽셀 크기를 고른다 — 바깥 화면(class 1)은 건너뛴다", () => {
    const text = [
      "Port:", "    Class: Unknown", "    Port Identifier: com.apple.display.captureservice", "",
      "Port:", "    Class: Display", "    Display class: 1", "    Default width: 720", "    Default height: 480", "",
      "Port:", "    Class: Display", "    Display class: 0", "    Default width: 1206", "    Default height: 2622",
    ].join("\n");
    expect(parseMainDisplay(text)).toEqual({ width: 1206, height: 2622 });
    expect(parseMainDisplay("Port:\n    Class: Unknown")).toBeUndefined();
  });

  test("접근성 트리에서 보이고 글이 있는 요소를 점 좌표로 적는다", () => {
    const tree = {
      role: "AXApplication", label: " ", frame: { x: 0, y: 0, width: 402, height: 874 },
      children: [
        { role: "AXButton", label: "지도", value: "위젯", identifier: "지도", frame: { x: 30, y: 88, width: 162, height: 184.67 } },
        { role: "AXStaticText", label: "숨김", hidden: true, frame: { x: 0, y: 0, width: 10, height: 10 } },
        { role: "AXGroup", frame: { x: 0, y: 0, width: 10, height: 10 }, children: [{ role: "AXButton", label: "끄기", enabled: false, frame: { x: 0, y: 800, width: 40, height: 40 } }] },
      ],
    };
    expect(describeAccessibility(tree).split("\n")).toEqual([
      `- Button "지도" "위젯" id=지도 center=(111, 180) frame=30,88 162×185`,
      `- Button "끄기" (disabled) center=(20, 820) frame=0,800 40×40`,
    ]);
    expect(describeAccessibility({ role: "AXApplication" })).toBe("No accessible elements are on screen.");
  });
});

describe("adb", () => {
  test("adb devices -l 에서 시리얼·상태·이름표를 읽고 데몬의 안내는 건너뛴다", () => {
    const text = [
      "* daemon not running; starting now at tcp:5037", "* daemon started successfully", "List of devices attached",
      "R5CT1234ABC            device usb:1-1 product:b0qksx model:SM_S908N device:b0q transport_id:3",
      "emulator-5554          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 device:emu64a transport_id:1",
      "0123456789ABCDEF       unauthorized usb:1-2 transport_id:5",
      "adb-R5CT1234ABC-x7Yz._adb-tls-connect._tcp device product:panther model:Pixel_7 device:panther transport_id:6",
      "",
    ].join("\n");
    expect(parseAdbDevices(text)).toEqual([
      { serial: "R5CT1234ABC", state: "device", props: { usb: "1-1", product: "b0qksx", model: "SM_S908N", device: "b0q", transport_id: "3" } },
      { serial: "emulator-5554", state: "device", props: { product: "sdk_gphone64_arm64", model: "sdk_gphone64_arm64", device: "emu64a", transport_id: "1" } },
      { serial: "0123456789ABCDEF", state: "unauthorized", props: { usb: "1-2", transport_id: "5" } },
      { serial: "adb-R5CT1234ABC-x7Yz._adb-tls-connect._tcp", state: "device", props: { product: "panther", model: "Pixel_7", device: "panther", transport_id: "6" } },
    ]);
  });

  test("실기기의 이름은 getprop 의 마켓 이름·모델이고, 곁말은 실기기·무선과 Android 판이다. 승인 전이면 까닭과 함께 붙일 수 없다", () => {
    const props = parseGetprop("[ro.product.model]: [SM-S908N]\n[ro.build.version.release]: [15]\n[ro.product.marketname]: []\n");
    expect(physicalView({ serial: "R5CT", state: "device", props: {} }, props)).toEqual({
      id: "R5CT", platform: "android", name: "SM-S908N", detail: "실기기 · Android 15", physical: true, power: "booted",
    });
    expect(physicalView({ serial: "192.168.0.12:5555", state: "device", props: {} }, parseGetprop("[ro.product.marketname]: [Galaxy S24]\n"))).toMatchObject({
      name: "Galaxy S24", detail: "무선 실기기", power: "booted",
    });
    expect(physicalView({ serial: "0123", state: "unauthorized", props: { model: "Pixel_7" } }, undefined)).toEqual({
      id: "0123", platform: "android", name: "Pixel 7", detail: "실기기", physical: true, power: "blocked", reason: blockedReason("unauthorized"),
    });
    expect(blockedReason("offline")).toContain("다시 꽂거나");
  });

  test("dumpsys display 의 논리 화면은 회전을 반영한 크기다. 없으면 wm size 의 덮은 크기가 먼저다", () => {
    const line = `    mOverrideDisplayInfo=DisplayInfo{"Built-in Screen", displayId 0, displayGroupId 0, FLAG_SECURE, real 2400 x 1080, largest app 2400 x 2400, rotation 1, density 390}`;
    expect(parseDisplayInfo(line)).toEqual({ width: 2400, height: 1080, rotation: 1 });
    expect(parseDisplayInfo("Physical size: 1080x2400\nOverride size: 720x1600\n")).toEqual({ width: 720, height: 1600, rotation: 0 });
    expect(parseDisplayInfo("Physical size: 1080x2400\n")).toEqual({ width: 1080, height: 2400, rotation: 0 });
    expect(parseDisplayInfo("dumpsys: not found")).toBeUndefined();
  });

  test("input text 의 빈칸은 %s 로, 셸에는 작은따옴표로 넘긴다", () => {
    expect(inputTextArgument("hello world")).toBe("'hello%sworld'");
    expect(inputTextArgument("it's & <ok>")).toBe("'it'\\''s%s&%s<ok>'");
  });

  test("PNG 머리에서 크기를 읽는다", () => {
    const png = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 4, 0x38, 0, 0, 9, 0x60]);
    expect(pngSize(png)).toEqual({ width: 1080, height: 2400 });
    expect(pngSize(Uint8Array.from([1, 2, 3]))).toBeUndefined();
  });

  test("screenrecord 의 크기는 기기 비율에 맞춰 8의 배수로, 기기보다 크지 않게", () => {
    expect(videoSize({ width: 1080, height: 2400 }, { width: 800, height: 1600 })).toEqual({ width: 720, height: 1600 });
    expect(videoSize({ width: 1080, height: 2400 }, { width: 4000, height: 4000 })).toEqual({ width: 864, height: 1920 });
    expect(videoSize({ width: 2400, height: 1080 }, { width: 600, height: 1200 })).toEqual({ width: 600, height: 272 });
  });
});
