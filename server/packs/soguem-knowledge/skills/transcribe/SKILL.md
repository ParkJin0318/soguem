---
name: transcribe
description: >-
  `soguem wiki transcribe` 로 음성·영상을 완전 로컬(TinyASR)에서 시각이 붙은 마크다운 전사본으로 만들고, 전사가 조용히 빠뜨린 구간을
  커버리지 검사로 찾아 다시 묻는다. 전사 뒤에 미전사 초·반복 접음을 읽는다. `soguem wiki add` 가 vault 에 음성·영상을 넣을 때
  부르는 도구이고, 원본을 넣지 않고 결과만 볼 때 직접 부른다. "전사해줘", "받아쓰기", "이 영상 내용 텍스트로", "강의 녹화 전사",
  "회의 녹음 옮겨줘", "자막 뽑아줘" 같은 요청에 쓴다. 앱이 녹음한 미팅은 이 길이 아니라 soguem-meeting:cli 다. 환경과 판 고정은 soguem-knowledge:vault 의 references/tools.md.
allowed-tools: >-
  Bash(soguem wiki transcribe:*) Bash(soguem wiki setup:*)
---

# 전사 (soguem-knowledge:transcribe)

`soguem wiki transcribe <파일> --out-dir <곳>` 은 음성·영상을 `<이름>-전사.md` 로 바꾼다(soguem 의 `rust/crates/server-data/resources/wiki/transcribe.py` 가 앱의 전사 도구 `meeting-audio transcribe` 를 부른다). 완전 로컬이라 파일이 밖으로 나가지 않는다. `soguem wiki add` 가 음성·영상을 넣을 때 같은 도구를 부르니, 원본을 넣는 길이면 soguem-knowledge:vault 의 ingest 절차를 따르고 결과를 읽을 때 이 스킬의 「전사 뒤에 할 일」을 본다.

`soguem wiki transcribe` 뒤의 인자는 스크립트에 그대로 간다(옵션은 아래 표). vault 를 읽지 않아 어느 디렉터리에서든 같은 명령이다. 바깥 명령 ffmpeg·ffprobe 가 있어야 한다. 모델(미리 받는 `soguem wiki setup`)은 soguem-knowledge:vault 의 `references/tools.md`(`${CLAUDE_SKILL_DIR}/../vault/references/tools.md`) 다.

## 작동

핵심은 모델이 아니라 커버리지 검사다. 모델은 알아듣지 못한 구간을 비운 채 성공을 돌려주니 검사가 없으면 얼마가 빠졌는지 모른다. 여럿이 멀리서 작게 말한 강의실 녹음은 5분 가운데 2분 넘게 비었다. 스크립트는 빈 구간을 세고, 있으면 그 구간만 잘라 다시 묻고, 끝내 못 채운 초를 프론트매터 `transcript_missing_seconds` 에 남긴다.

규칙: 소리는 16kHz 모노로만 바꾸고 게인은 건드리지 않는다. 줄은 문장 부호와 1초 넘는 쉼에서 나누고, 갭은 10초부터 보고, 연속 중복 줄을 접고, 결측은 접기 전에 센다. 같은 전사 도구를 soguem 앱의 미팅 전사가 쓰니 규칙을 바꾸면 그쪽과 맞는지 본다.

파일은 여러 개를 한 번에 넘겨도 된다. `--name` 은 입력 순서대로 출력 이름 겸 제목이 되고, 스크립트가 「-전사」를 스스로 붙인다(이름에 미리 넣지 않는다). ffmpeg 가 읽는 형식은 그대로 받는다.

```bash
soguem wiki transcribe talk_1.mp4 talk_2.mp4 --name 1부 --name 2부 --out-dir ./out \
  --meta "series: sample-talk" --meta "part: 1" --prompt "BM25, 재순위 모델, 임베딩"
```

| 옵션 | 쓰임 |
|---|---|
| `--prompt` · `--prompt-file` | 고유명사·전문용어를 쉼표나 줄바꿈으로 나열한다. 그 낱말과 소리가 비슷하면 그 낱말로 적는다. 문장으로 쓰지 않는다(긴 구절은 버린다). 64개까지 읽으니 중요한 것부터 쓴다. 영어 용어는 주지 않으면 한글 소리로 적히기 쉽다 |
| `--meta "key: value"` | 프론트매터에 줄을 더한다(반복 가능) |
| `--by` · `--type` | 프론트매터 `generated.by`·`type`(기본 `transcript`) |
| `--lang` | 기본 `ko`. 한 번에 한 언어만 듣는다. 다국어면 언어별로 나눠 돌린다. 처음 쓰는 언어는 모델(약 40MB)을 받는다 |
| `--gap-min` | 갭으로 볼 최소 초(기본 10) |
| `--no-second-pass` · `--json` | 재전사 끄기 · 세그먼트 원본을 `<이름>-세그먼트.json` 으로 저장 |
| `--overwrite` | 같은 이름의 출력을 덮어쓴다. 기본은 시작하기 전에 멈춘다. `raw/` 에 커밋한 전사본에는 쓰지 않고 다른 `--name` 으로 새 파일을 만든다 |

30분 녹음 한 편에 약 40초(M1 Pro). 10분을 넘길 만한 긴 녹음은 nohup 으로 떼어 돌린다(soguem-knowledge:vault 「명령」).

## 전사 뒤에 할 일

1. 「미전사 N초」를 읽는다. 0 이 아니면 그 구간이 실제로 무음인지 보고, 무음이 아니면 알린다. 숫자는 파일에 남으니 고쳐 쓰지 않는다.
2. 「반복 접음 N줄」은 바로 앞과 같은 줄을 접은 수다. 「네.」 같은 짧은 대답이면 정상이고, 긴 문장이 여러 번 접혔으면 그 자리를 들어 본다.
3. 인명·용어 오인식이 남는다. 위키 쪽에 옮길 때 바로잡고 전사 파일은 고치지 않는다.

## 위키에 넣을 때

이 스킬은 전사와 결과 읽기까지다. 원본을 `raw/` 에 넣는 것은 `soguem wiki add`(soguem-knowledge:vault 의 ingest)이고, 전사본을 읽어 source 쪽을 쓰는 것은 soguem-knowledge:page-write 스킬이다. 음성·영상 파일은 `raw/` 에 두지 않는다(`soguem wiki check` 가 막고, 다시 구할 곳은 manifest 에 남는다). 미전사 초는 그 쪽 「한계」에 적는다.

## 하지 않는 것

화자 분리, 자동 게인 보정, 에코 제거는 넣지 않았다. 강의·인터뷰 같은 단일 화자 녹음에서는 이득 없이 실패 지점만 늘린다. 여러 화자를 갈라야 하면 그때 따로 정한다.
