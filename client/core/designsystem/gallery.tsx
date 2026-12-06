import { useState, type ReactNode } from "react";
import { Bell, FileText, Plus, RefreshCw, Settings, Trash2 } from "lucide-react";
import { FormRow, NoticeBar, ProblemRow, ToggleRow } from "./form.tsx";
import {
  Badge, Banner, Bubble, Button, Card, Chip, Collapsible, ComboField, ConfirmDialog, ContextMenu, CopyButton, Dialog, Empty, Field, IconButton, InlineError,
  ListGroupHeader, ListRow, MarkedText, Menu, PageHeader, ProgressBar, SearchField, SectionTitle, Select, Shortcut, Slider, Spinner, StatusDot, Tabs, TextArea,
  TextField, TimePicker, Toggle, Tooltip, type ContextMenuAt, type MenuItem,
} from "./kit.tsx";
import { DetailColumn, ListColumn, ListDetail } from "./list-detail.tsx";
import { Markdown } from "./markdown.tsx";
import { Text, TreeList } from "./ui/index.ts";
import { CollapsibleCard, ReadingHeader } from "./reading.tsx";

const SAMPLE = `# 제목 하나

## 제목 둘

본문은 **굵은 글**과 \`인라인 코드\`, [링크](https://example.com), ~~지운 글~~을 섞습니다.

### 제목 셋

- 목록 하나
- 목록 둘
  - 안쪽 목록

1. 차례 하나
2. 차례 둘

- [x] 끝난 일
- [ ] 남은 일

> 인용 한 줄

\`\`\`ts
const answer = 42;
\`\`\`

| 열 | 값 |
|---|---|
| 가 | 1 |
| 나 | 2 |

---

<kbd>⌘</kbd> + <kbd>K</kbd> 로 엽니다.
`;

const COMBO = [
  { value: "develop", detail: "원격의 기본 브랜치", recommended: true }, { value: "main" },
  { value: "묶음의 첫 값", detail: "설명은 흐리게 붙는다", group: "묶음 이름" }, { value: "둘째 값", group: "묶음 이름" },
];

function Group(props: { title: string; children: ReactNode }) {
  return (
    <div className="vstack" style={{ gap: 12 }}>
      <SectionTitle>{props.title}</SectionTitle>
      {props.children}
    </div>
  );
}

function Line(props: { children: ReactNode }) {
  return <div className="hstack" style={{ flexWrap: "wrap", gap: 8 }}>{props.children}</div>;
}

export function KitGallery() {
  const [tab, setTab] = useState<"one" | "two" | "three">("one");
  const [view, setView] = useState<"split" | "unified">("split");
  const [text, setText] = useState("");
  const [search, setSearch] = useState("찾는 말");
  const [choice, setChoice] = useState<"a" | "b" | "c">("a");
  const [combo, setCombo] = useState("");
  const [time, setTime] = useState("23:30");
  const [on, setOn] = useState(true);
  const [off, setOff] = useState(false);
  const [level, setLevel] = useState(0.4);
  const [step, setStep] = useState(14);
  const [row, setRow] = useState(1);
  const [pressed, setPressed] = useState(true);
  const [confirm, setConfirm] = useState(false);
  const [dialog, setDialog] = useState(false);
  const [bare, setBare] = useState(false);
  const [menuChecked, setMenuChecked] = useState(true);
  const [context, setContext] = useState<ContextMenuAt | null>(null);
  const [folded, setFolded] = useState(true);
  const [detail, setDetail] = useState(true);
  const menu: MenuItem[] = [
    { label: "체크 항목", onSelect: () => setMenuChecked((value) => !value), checked: menuChecked },
    { label: "이름 바꾸기", onSelect: () => {} },
    { label: <><FileText size={14} />아이콘과 글</>, onSelect: () => {} },
    { label: "꺼진 항목", onSelect: () => {}, disabled: true },
    { label: "묶음의 첫 항목", onSelect: () => {}, section: "묶음 이름" },
    { label: "선 아래 항목", onSelect: () => {}, divider: true },
    { label: "삭제", onSelect: () => {}, danger: true },
  ];
  return (
    <>
    <ListDetail open={detail} onBack={() => setDetail(false)} backLabel="부품">
      <ListColumn label="부품 목록">
        <PageHeader title="부품" subtitle="목록 쪽 — 행을 누르면 상세 쪽으로 넘어갑니다" divider={false}>
          <IconButton label="새로 고침"><RefreshCw size={16} /></IconButton>
          <IconButton label="추가"><Plus size={16} /></IconButton>
        </PageHeader>
        <div className="page-gutter" style={{ paddingBottom: 8 }}><SearchField value={search} onChange={setSearch} placeholder="찾기" pending /></div>
        <div className="scroll page-gutter">
          <ListGroupHeader>오늘</ListGroupHeader>
          {[0, 1, 2].map((index) => (
            <ListRow key={index} selected={row === index} onSelect={() => { setRow(index); setDetail(true); }}>
              <div className="hstack">
                <StatusDot role={index === 0 ? "brand" : index === 1 ? "accent" : undefined} pulse={index === 1} />
                <span className="truncate" style={{ flex: 1 }}>목록 행 {index + 1}</span>
                <span className="caption">3분 전</span>
              </div>
              <div className="caption truncate"><MarkedText parts={[{ text: "행의 둘째 줄은 " }, { text: "미리보기", mark: true }, { text: "입니다" }]} /></div>
            </ListRow>
          ))}
          <ListGroupHeader>어제</ListGroupHeader>
          <ListRow><span className="truncate">고르지 않은 행</span></ListRow>
          <ListGroupHeader>트리 — TreeList</ListGroupHeader>
          <TreeList
            density="compact" aria-label="트리"
            items={[
              { id: "open", label: "펼친 폴더", isExpanded: true, children: [
                { id: "picked", label: "고른 문서", startContent: <FileText size={16} />, isSelected: true },
                { id: "other", label: "다른 문서", startContent: <FileText size={16} /> },
              ] },
              { id: "closed", label: "접힌 폴더", isExpanded: false, children: [{ id: "inner", label: "안의 문서" }] },
            ]}
          />
        </div>
      </ListColumn>
      <DetailColumn>
        <ReadingHeader title="리딩 뷰 머리" meta={<span>9월 14일 15:02 · 메타 줄</span>} actions={<Button size="sm">동작</Button>} />
        <div className="scroll">
          <div className="readable stack" style={{ padding: "8px 32px 96px" }}>
            <Group title="버튼">
              <Line>
                <Button>기본</Button>
                <Button variant="primary">주 동작</Button>
                <Button variant="brand">판단</Button>
                <Button variant="danger">삭제</Button>
                <Button variant="ghost">보조</Button>
                <Button variant="link">글 속 동작</Button>
              </Line>
              <Line>
                <Button size="sm">작게</Button>
                <Button size="sm" variant="primary">작게</Button>
                <Button size="xs">더 작게</Button>
                <Button size="sm" variant="ghost">작은 보조</Button>
                <Button size="sm" variant="danger"><Trash2 size={14} />지우기</Button>
              </Line>
              <Line>
                <Button disabled>꺼짐</Button>
                <Button variant="primary" disabled>꺼짐</Button>
                <Button pending>처리 중</Button>
                <Button variant="primary" pending>처리 중</Button>
                <Button><Bell size={14} />아이콘과</Button>
                <Button variant="primary">보내기<Shortcut keys={["⌘", "⏎"]} /></Button>
                <Button title="툴팁이 붙은 버튼입니다">제목이 있는</Button>
                <Button aria-pressed={pressed} onClick={() => setPressed((value) => !value)}>켜 둔 버튼</Button>
              </Line>
              <Line>
                <IconButton label="설정 (xs)" size="xs"><Settings size={14} /></IconButton>
                <IconButton label="설정"><Settings size={16} /></IconButton>
                <IconButton label="설정 (md)" size="md"><Settings size={16} /></IconButton>
                <IconButton label="눌린 상태" aria-pressed={pressed} onClick={() => setPressed((value) => !value)}><Settings size={16} /></IconButton>
                <IconButton label="꺼짐" disabled><Settings size={16} /></IconButton>
                <IconButton label="처리 중" pending><Settings size={16} /></IconButton>
                <CopyButton text="복사할 글" />
                <Shortcut keys={["⇧", "⌘", "P"]} />
                <Tooltip label="툴팁입니다"><span className="muted" data-gallery="tooltip">올려 보십시오</span></Tooltip>
                <span className="muted" title="title 속성도 같은 툴팁으로 뜹니다" data-gallery="title">title 속성</span>
              </Line>
            </Group>

            <Group title="떠 있는 것">
              <Line>
                <Menu trigger={(open, isOpen) => <Button data-gallery="menu" aria-pressed={isOpen} onClick={open}>메뉴</Button>} items={menu} />
                <Menu align="right" trigger={(open) => <IconButton label="오른쪽 맞춤 메뉴" onClick={open}><Plus size={16} /></IconButton>} items={menu.slice(1, 4)} />
                <Button data-gallery="context" onClick={(event) => setContext({ button: event.currentTarget.getBoundingClientRect() })}>단추에 붙인 메뉴</Button>
                <div
                  className="outlined-box muted" data-gallery="context-area" style={{ padding: "6px 12px" }}
                  onContextMenu={(event) => { event.preventDefault(); setContext({ x: event.clientX, y: event.clientY }); }}
                >
                  여기를 우클릭
                </div>
                <Button data-gallery="dialog" onClick={() => setDialog(true)}>창 열기</Button>
                <Button data-gallery="bare" onClick={() => setBare(true)}>제목 없는 창</Button>
                <Button data-gallery="confirm" onClick={() => setConfirm(true)}>확인 창</Button>
              </Line>
            </Group>

            <Group title="칩 · 배지 · 표시">
              <Line>
                <Chip>중립</Chip>
                <Chip role="accent">진행</Chip>
                <Chip role="brand">판단 대기</Chip>
                <Chip role="blue">알림</Chip>
                <Chip role="green">완료</Chip>
                <Chip role="yellow">주의</Chip>
                <Chip role="red">실패</Chip>
                <Chip role="purple">병합</Chip>
                <Chip role="green"><Bell size={12} />아이콘과</Chip>
                <Badge count={3} />
                <Badge count={128} />
              </Line>
              <Line>
                <StatusDot label="중립" />
                <StatusDot role="accent" pulse label="진행 중" />
                <StatusDot role="brand" label="판단 대기" />
                <StatusDot role="green" label="완료" />
                <StatusDot role="yellow" label="주의" />
                <StatusDot role="red" label="실패" />
                <Spinner size={12} />
                <Spinner />
                <Spinner size={18} />
                <Spinner size={28} />
              </Line>
              <Line>
                <div style={{ width: 160 }}><ProgressBar value={0.42} label="기본" /></div>
                <div style={{ width: 160 }}><ProgressBar value={0.8} role="accent" label="강조" /></div>
                <div style={{ width: 160 }}><ProgressBar value={0.6} role="green" label="완료" /></div>
                <div style={{ width: 160 }}><ProgressBar value={0.95} role="red" height={4} label="가는 막대" /></div>
              </Line>
            </Group>

            <Group title="탭">
              <Line>
                <Tabs id="gallery" value={tab} onChange={setTab} options={[{ value: "one", label: "하나" }, { value: "two", label: <>둘<Chip>3</Chip></> }, { value: "three", label: "셋" }]} />
              </Line>
              <Line>
                <Tabs id="gallery-view" variant="segmented" value={view} onChange={setView} options={[{ value: "split", label: "나란히" }, { value: "unified", label: "한 열" }]} />
              </Line>
            </Group>

            <Group title="입력">
              <div className="stack" style={{ maxWidth: 420 }}>
                <Field label="이름" hint="힌트 한 줄">
                  <TextField value={text} onChange={setText} placeholder="입력하십시오" />
                </Field>
                <TextField value="꺼진 입력란" onChange={() => {}} disabled />
                <div className="hstack">
                  <TextField value={text} onChange={setText} placeholder="작은 입력란" size="sm" />
                  <Button size="sm">찾기</Button>
                </div>
                <SearchField value={search} onChange={setSearch} placeholder="찾는 동안 도는 표시" pending />
                <TextArea value={text} onChange={setText} placeholder="여러 줄" />
                <Select value={choice} onChange={setChoice} options={[{ value: "a", label: "첫째" }, { value: "b", label: "둘째" }, { value: "c", label: "셋째" }]} />
                <Select value="a" onChange={() => {}} options={[{ value: "a", label: "잠긴 선택" }]} disabled />
                <ComboField value={combo} onChange={setCombo} placeholder="고르거나 적으십시오" options={COMBO} />
                <ComboField value="후보가 없으면 그냥 입력란" onChange={() => {}} options={[]} />
                <Line>
                  <div style={{ width: 160 }}><TimePicker label="시각" value={time} onChange={setTime} /></div>
                  <div style={{ width: 160 }}><TimePicker label="잠긴 시각" value="07:05" onChange={() => {}} disabled /></div>
                  <span className="caption">{time}</span>
                </Line>
                <Line>
                  <Toggle checked={on} onChange={setOn} label="켜짐" />
                  <Toggle checked={off} onChange={setOff} label="꺼짐" />
                  <Toggle checked disabled onChange={() => {}} label="잠김" />
                  <Toggle checked={on} onChange={setOn} />
                </Line>
                <Slider label="값" min={0} max={1} value={level} onChange={setLevel} />
                <Slider label="눈금이 있는 값" min={12} max={18} step={1} value={step} onChange={setStep} />
                <Slider label="잠긴 값" min={0} max={10} step={1} value={3} onChange={() => {}} disabled />
              </div>
            </Group>

            <Group title="카드 · 폼">
              <Card title="일반 카드" trailing={<Chip role="green">정상</Chip>}>
                <div className="stack">
                  <FormRow label="폼 행" hint="설명은 컨트롤 위에 섭니다" help="도움말입니다">
                    <TextField value={text} onChange={setText} placeholder="값" />
                    <Button>찾기</Button>
                  </FormRow>
                  <FormRow label="고르는 행">
                    <Select value={choice} onChange={setChoice} options={[{ value: "a", label: "첫째" }, { value: "b", label: "둘째" }, { value: "c", label: "셋째" }]} />
                  </FormRow>
                  <ToggleRow label="토글 행" hint="켜고 끄는 것" help="도움말입니다" checked={on} onChange={setOn} />
                  <ToggleRow label="설명 없는 토글 행" checked={off} onChange={setOff} />
                  <div className="form-note">폼 아래에 붙는 안내 글입니다.</div>
                </div>
              </Card>
              <Card title="테두리 카드" style="outline">
                <Collapsible title="접는 묶음" trailing={<span className="caption">3</span>} defaultOpen>
                  <div className="muted" style={{ padding: "4px 0 0 24px" }}>펼친 본문입니다</div>
                </Collapsible>
                <Collapsible title="닫힌 묶음"><div /></Collapsible>
                <Collapsible title="바깥이 쥔 묶음" open={!folded} onToggle={(open) => setFolded(!open)}>
                  <div className="muted" style={{ padding: "4px 0 0 24px" }}>바깥의 값으로 열고 닫습니다</div>
                </Collapsible>
              </Card>
              <Card>제목 없는 카드입니다.</Card>
              <CollapsibleCard title="본문 밖 목록" count={2} initiallyExpanded>
                <Text as="div" type="body">백링크 하나 <Text type="supporting" color="secondary">wiki/concepts/one.html</Text></Text>
                <Text as="div" type="body">백링크 둘 <Text type="supporting" color="secondary">wiki/concepts/two.html</Text></Text>
              </CollapsibleCard>
            </Group>

            <Group title="알림 줄">
              <InlineError message="실패한 자리에 남는 오류입니다" onRetry={() => {}} onDismiss={() => {}} />
              <InlineError message="동작이 없는 오류입니다" />
              <ProblemRow label="전사">갖춰지지 않은 것을 그 자리에서 말합니다</ProblemRow>
              <ProblemRow>이름 없는 상태 줄입니다</ProblemRow>
              <NoticeBar>알려만 주는 줄입니다</NoticeBar>
            </Group>

            <Group title="대화 · 본문">
              <div className="hstack" style={{ justifyContent: "flex-end" }}><Bubble>내가 쓴 말은 오른쪽 말풍선입니다</Bubble></div>
              <Markdown source={SAMPLE} />
            </Group>

            <Group title="빈 상태">
              <div style={{ height: 200 }}><Empty title="아직 없습니다" hint="무엇을 하면 생기는지 적습니다"><Button>만들기</Button></Empty></div>
              <div style={{ height: 120 }}><Empty title="동작이 없는 빈 자리입니다" /></div>
            </Group>
          </div>
        </div>
        <Banner role="yellow">화면 아래에 뜨는 알림 띠입니다</Banner>
      </DetailColumn>
    </ListDetail>

      <ContextMenu at={context} items={menu} onClose={() => setContext(null)} />
      <Dialog
        open={dialog} onClose={() => setDialog(false)} title="편집 창"
        actions={<><Button onClick={() => setDialog(false)}>취소</Button><Button variant="primary" onClick={() => setDialog(false)}>저장</Button></>}
      >
        <Field label="이름" hint="창 안의 후보 판·선택 판·시각 판은 창 위에 뜹니다">
          <ComboField value={combo} onChange={setCombo} placeholder="고르거나 적으십시오" options={COMBO} />
        </Field>
        <Select value={choice} onChange={setChoice} options={[{ value: "a", label: "첫째" }, { value: "b", label: "둘째" }, { value: "c", label: "셋째" }]} />
        <div className="hstack">
          <div style={{ width: 160 }}><TimePicker label="시각" value={time} onChange={setTime} /></div>
          <Menu trigger={(open) => <Button data-gallery="dialog-menu" onClick={open}>창 안의 메뉴</Button>} items={menu} />
          <Button data-gallery="dialog-context" onClick={(event) => setContext({ button: event.currentTarget.getBoundingClientRect() })}>단추에 붙인 메뉴</Button>
        </div>
        <TextArea value={text} onChange={setText} placeholder="여러 줄" rows={2} />
      </Dialog>
      <Dialog open={bare} onClose={() => setBare(false)} width={360} label="제목 없는 창">
        <div>제목도 단추도 없는 창은 내용을 그대로 싣습니다.</div>
        <div className="hstack" style={{ justifyContent: "flex-end" }}><Button variant="primary" onClick={() => setBare(false)}>닫기</Button></div>
      </Dialog>
      <ConfirmDialog open={confirm} title="지우시겠습니까?" message="되돌릴 수 없습니다." confirmLabel="삭제" danger onConfirm={() => {}} onClose={() => setConfirm(false)} />
    </>
  );
}
