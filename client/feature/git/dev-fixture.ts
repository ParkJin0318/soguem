import { claimTopics, fixtureScene } from "../../core/ui/fixture.ts";
import {
  GIT_INTENTS, GIT_TOPIC, type GitBranchesValue, type GitChangedFile, type GitCommitDetailValue, type GitCommitItem, type GitCommitMessage, type GitCommitRangeValue,
  type GitCommitPerson, type GitDiffLine, type GitDiffValue, type GitHistoryValue, type GitIdentity, type GitInclusion, type GitRepositoryValue,
  type GitStateValue, type GitWorktreeItem, type GitCloningItem, type GitClonePreview, type GitHubRepositoriesValue, type GitHubRepositoryItem, type GitRepositoryItem,
  type GitCleanupValue, type GitPullAllRow, type GitPullAllValue,
} from "../../../shared/protocol/git.ts";
import { toISO } from "../../../shared/time.ts";
import type { CoreClient } from "../../core/data/client.ts";

const installed = new WeakSet<CoreClient>();
const ROOT = "/Users/me/Documents/GitHub/soguem";

const TEXT: Record<string, GitDiffLine[]> = {
  "server/feature/git/module.ts": lines([
    ["gap", "@@ -12 +12 @@ import { z } from \"zod\";"],
    ["context", "import type { AppHost, AppModule } from \"../../../core/host/host.ts\";", 12, 12],
    ["removed", "const POLL_MS = 5_000;", 13],
    ["added", "const POLL_MS = 3_000;", undefined, 13],
    ["added", "/** GitHub Desktop 의 `BackgroundFetcher` 기본 간격 */", undefined, 14],
    ["added", "const AUTO_FETCH_MS = 60 * 60 * 1000;", undefined, 15],
    ["context", "", 14, 16],
    ["gap", "@@ -80 +82 @@ class GitModule implements AppModule {"],
    ["context", "  private publish(): void {", 80, 82],
    ["removed", "    this.host.publish(\"git\", this.value());", 81],
    ["added", "    const value = this.value();", undefined, 83],
    ["added", "    if (value === undefined) return;", undefined, 84],
    ["added", "    this.host.publish(GIT_TOPIC, value);", undefined, 85],
    ["context", "  }", 82, 86],
  ]),
  "client/feature/git/git.css": lines([
    ["gap", "@@ -0,0 +1,3 @@"],
    ["added", "/* Git 탭 — GitHub Desktop 의 배치를 이 앱의 토큰으로 그린다 */", undefined, 1],
    ["added", ".git { display: flex; flex-direction: column; height: 100%; }", undefined, 2],
    ["added", ".git-split { --list-width: 320px; flex: 1; }", undefined, 3],
  ]),
  "docs/old-notes.md": lines([["gap", "@@ -1,2 +0,0 @@"], ["removed", "# 옛 메모", 1], ["removed", "옮긴 뒤 지운다.", 2]]),
  "README.md": lines([["gap", "@@ -40 +40 @@ ## 모듈"], ["context", "| 플러그인 | pack 과 전역 묶음을 읽는다 |", 40, 40], ["added", "| Git | GitHub Desktop 을 옮긴 탭 |", undefined, 41]]),
  "server/core/data/local-store.ts": lines([
    ["gap", "@@ -40 +40 @@"], ["context", "  \"project\", \"projectEntry\", \"projectLog\",", 40, 40],
    ["added", "<<<<<<< HEAD", undefined, 41], ["added", "  \"gitRepository\",", undefined, 42], ["added", "=======", undefined, 43],
    ["added", "  \"gitRepo\",", undefined, 44], ["added", ">>>>>>> feature/git", undefined, 45],
  ]),
};

type Row = [GitDiffLine["kind"], string, number?, number?];

function lines(rows: Row[]): GitDiffLine[] {
  let hunk = -1;
  return rows.map(([kind, text, oldNumber, newNumber], id) => {
    if (kind === "gap") hunk += 1;
    return { id, kind, text, hunk, ...(oldNumber !== undefined ? { oldNumber } : {}), ...(newNumber !== undefined ? { newNumber } : {}) };
  });
}

function picture(width: number, height: number, draw: (context: CanvasRenderingContext2D) => void): string {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext("2d")!;
  draw(context);
  return canvas.toDataURL("image/png");
}

function logo(color: string, offset: number, label: string) {
  return (context: CanvasRenderingContext2D) => {
    context.fillStyle = color;
    context.beginPath();
    context.roundRect(24, 24, 272, 272, 56);
    context.fill();
    context.fillStyle = "#ffffff";
    context.beginPath();
    context.arc(160 + offset, 140, 64, 0, Math.PI * 2);
    context.fill();
    context.font = "bold 40px sans-serif";
    context.textAlign = "center";
    context.fillText(label, 160, 268);
  };
}

function portrait(from: string, to: string): string {
  return picture(64, 64, (context) => {
    const gradient = context.createLinearGradient(0, 0, 64, 64);
    gradient.addColorStop(0, from);
    gradient.addColorStop(1, to);
    context.fillStyle = gradient;
    context.fillRect(0, 0, 64, 64);
    context.fillStyle = "rgb(255 255 255 / 0.85)";
    context.beginPath();
    context.arc(32, 25, 11, 0, Math.PI * 2);
    context.fill();
    context.beginPath();
    context.ellipse(32, 60, 21, 17, 0, 0, Math.PI * 2);
    context.fill();
  });
}

const AVATARS: Readonly<Record<string, string>> = {
  "android.dev": portrait("#2a78d6", "#7b60dc"), "design.lead": portrait("#c94870", "#aa6510"), Claude: portrait("#d97757", "#b8552f"),
};

function person(name: string, role: string): GitCommitPerson {
  return { name, email: `${name}@example.com`, role, ...(AVATARS[name] !== undefined ? { avatar: AVATARS[name] } : {}) };
}

function attributionOf(people: readonly GitCommitPerson[]): string {
  return people.length <= 2 ? people.map((one) => one.name).join(", ") : `${people.length}명`;
}

const COMMITS: GitCommitItem[] = ([
  ["Git 탭 — GitHub Desktop 흐름을 옮긴다 (#212)", ["android.dev", "Claude"], 0.2, true],
  ["설정 화면의 준비 상태에 git 줄을 더한다", ["android.dev"], 26, true],
  ["위키 사이드바의 접힌 폴더를 기억한다", ["design.lead", "android.dev", "Claude", "qa.lead"], 30, false],
  ["입력란의 한도 문구가 훅마다 깜빡이던 것을 고친다", ["qa.lead"], 52, false],
  ["미팅 전사의 빈 구간을 제자리에 끼운다", ["android.dev", "design.lead", "Claude"], 75, false],
] as const).map(([summary, names, hours, unpushed], index) => {
  const people = names.map((name, at) => person(name, at === 0 ? "작성자" : "공동 작성자"));
  return {
    sha: `${(index + 10).toString(16)}${"0".repeat(38)}`, shortSha: `${(index + 10).toString(16)}00000`, summary, people, attribution: attributionOf(people),
    at: hoursAgo(hours), tags: index === 3 ? ["build-212"] : index === 1 ? ["v0.9.0"] : [], unpushedTags: index === 1 ? ["v0.9.0"] : [],
    unpushed, local: unpushed, resettable: index > 0 && index <= 2, merge: false, head: index === 0,
    ...(unpushed ? {} : { webURL: `https://github.com/acme/soguem/commit/${(index + 10).toString(16)}${"0".repeat(38)}` }),
  };
});

const CO_AUTHORS: GitIdentity[] = ["Claude", "design.lead", "qa.lead"].map((name) => {
  const { role: _role, ...identity } = person(name, "");
  return identity;
});

const BRANCHES: GitBranchesValue = {
  current: "feature/git-tab", hasChanges: true, leaveLabel: "변경을 feature/git-tab 에 숨겨 둡니다", bringLabel: "변경을 새 브랜치로 가져갑니다",
  groups: [
    { title: "기본 브랜치", branches: [{ name: "main", remoteOnly: false, current: false, at: hoursAgo(5), upstream: "origin/main", worktree: { path: `${ROOT}`, name: "soguem" } }] },
    { title: "최근 브랜치", branches: [
      { name: "feature/git-tab", remoteOnly: false, current: true, at: hoursAgo(0.3) },
      { name: "release", remoteOnly: false, current: false, at: hoursAgo(20), upstream: "origin/release" },
    ] },
    { title: "다른 브랜치", branches: [
      { name: "fix/wiki-click", remoteOnly: true, current: false, at: hoursAgo(50) },
      { name: "feature/devices", remoteOnly: false, current: false, at: hoursAgo(28), worktree: { path: `${ROOT}/.claude/worktrees/devices`, name: "devices" } },
    ] },
  ],
};

function gitHubRepository(fullName: string, extra: Partial<GitHubRepositoryItem> = {}): GitHubRepositoryItem {
  return {
    fullName, name: fullName.split("/")[1]!, url: `https://github.com/${fullName}.git`, webURL: `https://github.com/${fullName}`,
    private: false, fork: false, archived: false, ...extra,
  };
}

const CLEANUP: GitCleanupValue = {
  base: "develop", baseLabel: "develop 기준 · 마지막 가져오기 12분 전", canFetch: true,
  branchNote: "기본 브랜치(develop)와 보호 이름(main·master·develop·trunk·release 류)은 싣지 않습니다.",
  branchGroups: [
    {
      title: "develop 에 병합됨", detail: "커밋이 모두 develop 에 들어 있어 지워도 잃는 것이 없습니다.",
      branches: [
        { name: "feature/clone-dialog", detail: "origin/feature/clone-dialog 가 원격에서 사라졌습니다.", at: hoursAgo(240), force: false, checked: true, kept: false },
        { name: "feature/image-diff", detail: "origin/feature/image-diff 가 원격에서 사라졌습니다.", at: hoursAgo(170), force: false, checked: true, kept: false },
        { name: "fix/avatar-retry", detail: "로컬에만 있습니다.", at: hoursAgo(52), force: false, checked: true, kept: false },
        { name: "backup/git-tab-1020", detail: "로컬에만 있습니다.", at: hoursAgo(800), force: false, checked: true, kept: false },
      ],
    },
    {
      title: "원격에서 사라짐 · 병합 안 됨", detail: "따라가던 원격 브랜치가 없어졌지만 develop 에 없는 커밋이 있습니다. 스쿼시로 병합했다면 기록에 남지 않습니다 — 확인한 것만 강제로 지웁니다.",
      branches: [
        { name: "feature/reorder", detail: "origin/feature/reorder 가 원격에서 사라졌습니다 · develop 에 없는 커밋 4개.", at: hoursAgo(120), force: true, checked: false, kept: false },
      ],
    },
    {
      title: "남겨 두는 브랜치", detail: "병합됐거나 원격에서 사라졌지만 지금 쓰는 중이라 지우지 않습니다.",
      branches: [
        { name: "feature/devices", detail: "devices worktree 가 쓰는 중입니다.", at: hoursAgo(30), force: false, checked: false, kept: true },
      ],
    },
  ],
  stashes: [
    { sha: "a".repeat(40), name: "stash@{0}", message: "브랜치를 바꿀 때 남겨 둔 변경", branch: "feature/git-tab", at: hoursAgo(3), desktop: true, current: true },
    { sha: "b".repeat(40), name: "stash@{1}", message: "작업 중이던 변경 · 4f1c2ab 체리픽 todo 다듬기", branch: "feature/reorder", at: hoursAgo(76), desktop: false, current: false },
    { sha: "c".repeat(40), name: "stash@{2}", message: "실험: 줄 고르기 손잡이", branch: "develop", at: hoursAgo(400), desktop: false, current: false },
  ],
  worktrees: [
    { path: `${ROOT}/.claude/worktrees/old-spike`, name: "old-spike", location: "~/Documents/GitHub/soguem/.claude/worktrees/old-spike", description: "spike/old", action: "prune", detail: "폴더가 사라졌습니다. 저장소에 남은 등록만 걷습니다." },
    { path: `${ROOT}/.claude/worktrees/devices`, name: "devices", location: "~/Documents/GitHub/soguem/.claude/worktrees/devices", description: "feature/devices", action: "remove", detail: "develop 에 병합된 브랜치를 씁니다.", locked: "열린 세션이 쓰는 중입니다. 세션을 보관하거나 닫으면 지울 수 있습니다." },
  ],
  empty: false,
};

const PULLED: Omit<GitPullAllRow, "id" | "name" | "location">[] = [
  { status: "updated", label: "커밋 3개를 받았습니다", detail: "main ← origin/main" },
  { status: "current", label: "이미 최신입니다", detail: "develop" },
  { status: "skipped", label: "가져오기만 했습니다", detail: "커밋하지 않은 변경이 2개 있습니다." },
  { status: "failed", label: "가져오지 못했습니다", detail: "원격에 로그인하지 못했습니다. 터미널에서 git 자격 증명(키체인·SSH 키)을 확인해 주십시오." },
];

const GITHUB: GitHubRepositoriesValue = {
  login: "android-dev",
  groups: [
    { title: "내 저장소", repositories: [
      gitHubRepository("android-dev/scripts", { private: true, description: "작업 자동화 스크립트" }),
      gitHubRepository("android-dev/desktop", { fork: true, description: "Focus on what matters instead of fighting with Git." }),
      gitHubRepository("android-dev/dotfiles"),
      gitHubRepository("android-dev/soguem", { private: true, description: "업무를 자동화하는 macOS 앱", listed: ROOT }),
      gitHubRepository("android-dev/notes", { listed: "/Users/me/Documents/GitHub/notes" }),
    ] },
    { title: "acme", repositories: [
      gitHubRepository("acme/.github"),
      gitHubRepository("acme/legacy-web", { private: true, archived: true }),
      gitHubRepository("acme/design-tokens", { private: true, description: "디자인 토큰과 생성 스크립트" }),
      gitHubRepository("acme/mobile-app", { private: true, description: "안드로이드 앱", listed: "/Users/me/Documents/GitHub/mobile-app" }),
      gitHubRepository("acme/mobile-app-ios", { private: true, description: "iOS 앱" }),
      ...Array.from({ length: 24 }, (_, index) => gitHubRepository(`acme/service-${String(index + 1).padStart(2, "0")}`, { private: index % 3 !== 0 })),
    ] },
    { title: "open-source-club", repositories: [gitHubRepository("open-source-club/study"), gitHubRepository("open-source-club/website", { archived: true })] },
  ],
};

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);
  const scene = fixtureScene("changes");

  const before = picture(320, 320, logo("#2a78d6", 0, "v1"));
  const after = picture(320, 320, logo("#7b60dc", 36, "v2"));
  const icon = picture(128, 128, (context) => {
    context.fillStyle = "#22865a";
    context.beginPath();
    context.arc(64, 64, 52, 0, Math.PI * 2);
    context.fill();
  });

  const conflict = scene === "conflict";
  const clean = scene === "clean";
  let files: GitChangedFile[] = clean ? [] : conflict ? [
    { path: "server/core/data/local-store.ts", status: "conflicted", statusLabel: "충돌", included: "all", conflict: { resolved: false, label: "충돌 1곳", oursLabel: "main 의 파일 쓰기", theirsLabel: "feature/git 의 파일 쓰기" } },
    { path: "README.md", status: "modified", statusLabel: "수정", included: "all" },
  ] : [
    { path: "server/feature/git/module.ts", status: "modified", statusLabel: "수정", included: "all" },
    { path: "assets/logo.png", status: "modified", statusLabel: "수정", included: "all" },
    { path: "assets/icon-new.png", status: "untracked", statusLabel: "새 파일", included: "all" },
    { path: "fonts/Pretendard.ttf", status: "modified", statusLabel: "수정", included: "all" },
    { path: "vendor/design-tokens", status: "modified", statusLabel: "수정", included: "all" },
    { path: "data/countries.json", status: "modified", statusLabel: "수정", included: "all" },
    { path: "scripts/release.sh", status: "modified", statusLabel: "수정", included: "all" },
    { path: "docs/old-notes.md", status: "deleted", statusLabel: "삭제", included: "all" },
    { path: "client/feature/git/git.css", status: "untracked", statusLabel: "새 파일", included: "all" },
    { path: "README.md", status: "renamed", oldPath: "README.old.md", statusLabel: "이동", included: "none" },
  ];
  const excluded = new Map<string, Set<number>>(files.filter((file) => file.included === "none").map((file) => [file.path, new Set(changed(file.path))]));
  const worktreeAll: GitWorktreeItem[] = [
    { path: ROOT, name: "soguem", location: "~/Documents/GitHub/soguem", description: "main", branch: "main", main: true, current: false, missing: false, locked: "주 worktree 는 지우거나 옮길 수 없습니다." },
    { path: `${ROOT}/.claude/worktrees/git-tab`, name: "git-tab", location: "~/Documents/GitHub/soguem/.claude/worktrees/git-tab", description: "feature/git-tab", branch: "feature/git-tab", main: false, current: true, missing: false },
    { path: `${ROOT}/.claude/worktrees/devices`, name: "devices", location: "~/Documents/GitHub/soguem/.claude/worktrees/devices", description: "feature/devices", branch: "feature/devices", main: false, current: false, missing: false, locked: "열린 세션이 쓰는 중입니다. 세션을 보관하거나 닫으면 지울 수 있습니다." },
    { path: `${ROOT}/.claude/worktrees/soguem-3f2a1b`, name: "soguem-3f2a1b", location: "~/Documents/GitHub/soguem/.claude/worktrees/soguem-3f2a1b", description: "c4d1e2f", main: false, current: false, missing: false },
    { path: `${ROOT}/.claude/worktrees/old-spike`, name: "old-spike", location: "~/Documents/GitHub/soguem/.claude/worktrees/old-spike", description: "spike/old", branch: "spike/old", main: false, current: false, missing: true },
  ];
  let worktrees = conflict ? [] : worktreeAll;
  let cloning: GitCloningItem[] = [];
  let pulling: GitPullAllValue | undefined;
  const cloned: GitRepositoryItem[] = [];
  let tick = 0;

  const clonePlan = (input: Record<string, unknown>): GitClonePreview => {
    const url = String(input.url ?? "").trim();
    const parent = String(input.parent ?? "/Users/me/Documents/GitHub");
    const home = (path: string) => path.replace(/^\/Users\/me/, "~");
    const known = GITHUB.groups.flatMap((group) => group.repositories).find((item) => item.url === url || item.fullName === url);
    const folder = url.split(/[/:]/).filter((part) => part !== "").at(-1)?.replace(/\.git$/, "");
    if (url === "" || folder === undefined) return { parent, path: parent, location: home(parent), hint: "", confirmLabel: "클론", blocked: "저장소 주소나 GitHub 의 주인/이름을 적어 주십시오." };
    if (known?.listed !== undefined) {
      return { parent, path: known.listed, location: home(known.listed), hint: `${known.fullName} 는 목록에 있는 저장소입니다. 클론하지 않고 그 저장소를 엽니다.`, confirmLabel: "열기" };
    }
    const path = `${parent}/${folder}`;
    if (folder === "dotfiles") return { parent, path, location: home(path), hint: "", confirmLabel: "클론", blocked: "그 자리에 파일이 있는 폴더가 이미 있습니다. git 은 빈 폴더에만 클론합니다 — 다른 자리를 골라 주십시오." };
    return { parent, path, location: home(path), hint: `${known?.fullName ?? url} 를 클론합니다.`, confirmLabel: "클론" };
  };

  const inclusion = (path: string): GitInclusion => {
    const out = excluded.get(path)?.size ?? 0;
    const total = changed(path).length;
    return out === 0 ? "all" : total > 0 && out >= total ? "none" : out > 0 && total === 0 ? "none" : "partial";
  };
  const value = (): GitStateValue => {
    files = files.map((file) => ({ ...file, included: inclusion(file.path) }));
    const included = files.filter((file) => file.included !== "none").length;
    const all = files.every((file) => file.included === "all") ? "all" : files.every((file) => file.included === "none") ? "none" : "partial";
    const branch = conflict ? "main" : "feature/git-tab";
    const repository: GitRepositoryValue = {
      id: worktrees.find((worktree) => worktree.current)?.path ?? ROOT, name: "soguem", branch, branchLabel: branch, branchDetail: "현재 브랜치",
      unborn: false, files, includeAll: files.length === 0 ? "none" : all,
      worktrees: worktrees.length > 0 ? worktrees : [worktreeAll[0]!], worktreeHome: { path: `${ROOT}/.claude/worktrees`, location: "~/Documents/GitHub/soguem/.claude/worktrees" },
      remote: clean
        ? { kind: "push", label: "origin 에 푸시", detail: "마지막 가져오기 3분 전", ahead: 2, behind: 0, enabled: true, diverged: false, tags: 0 }
        : { kind: "pull", label: "origin 끌어오기", detail: "마지막 가져오기 12분 전", ahead: 2, behind: 1, enabled: true, diverged: true, tags: 0 },
      changesLabel: files.length === 0 ? "변경 없음" : `변경된 파일 ${files.length}개`,
      commitLabel: included === 0 ? `${branch} 에 커밋` : `파일 ${included}개를 ${branch} 에 커밋`,
      canCommit: !conflict && included > 0,
      ...(!conflict && files.length > 0 && included === 0 ? { commitHint: "커밋할 파일을 골라 주십시오." } : {}),
      ...(conflict ? { conflict: { kind: "merge", title: "병합하는 중입니다", detail: "feature/git → main · 충돌 파일 1개 가운데 1개가 남았습니다", canContinue: false, continueLabel: "병합 커밋 만들기", abortLabel: "병합 중단" } } : {}),
      ...(scene === "changes" ? { stash: { label: "숨긴 변경 2개", files: [{ path: "client/app/views.tsx", statusLabel: "수정" }, { path: "notes.txt", statusLabel: "추가" }] } } : {}),
      lastCommit: {
        sha: COMMITS[0]!.sha, summary: COMMITS[0]!.summary, at: COMMITS[0]!.at, undoable: true, recent: clean,
        message: { summary: COMMITS[0]!.summary, description: "변경 목록·줄 고르기·브랜치·기록을 옮겼다." },
      },
      author: { name: "android.dev", email: "android.dev@example.com", avatar: AVATARS["android.dev"]! },
      head: COMMITS[0]!.sha, stamp: `fixture-${tick}`,
    };
    const busy = { ...(cloning.length > 0 ? { cloning } : {}), ...(pulling !== undefined ? { pullAll: pulling } : {}) };
    return scene === "empty" ? { repositories: cloned, ...busy } : {
      repositories: [
        { id: ROOT, name: "soguem", location: "~/Documents/GitHub/soguem", missing: false, gitHub: { fullName: "android-dev/soguem", webURL: "https://github.com/android-dev/soguem" } },
        { id: "/Users/me/Documents/GitHub/mobile-app", name: "mobile-app", location: "~/Documents/GitHub/mobile-app", missing: false, gitHub: { fullName: "acme/mobile-app", webURL: "https://github.com/acme/mobile-app" } },
        { id: "/Users/me/Documents/GitHub/notes", name: "notes", location: "~/Documents/GitHub/notes", missing: false, gitHub: { fullName: "android-dev/notes", webURL: "https://github.com/android-dev/notes" } },
        { id: "/Users/me/scratch/spike", name: "spike", location: "~/scratch/spike", missing: false },
        ...cloned,
      ],
      selectedID: ROOT, repository, ...busy,
    };
  };

  const diffFor = (path: string, source: { kind: string }, force: boolean): GitDiffValue => {
    const base = { path, version: "fixture", lines: [], selectable: false };
    switch (path) {
      case "assets/logo.png": return { ...base, kind: "image", image: { before: { src: before, sizeLabel: "18.4 KB" }, after: { src: after, sizeLabel: "21.1 KB" }, changeLabel: "+2.7 KB (115%)", change: "grew" } };
      case "assets/icon-new.png": return { ...base, kind: "image", image: { after: { src: icon, sizeLabel: "3.2 KB" } } };
      case "fonts/Pretendard.ttf": return { ...base, kind: "binary", message: "바이너리 파일이 바뀌었습니다.", binary: { beforeLabel: "2.41 MB", afterLabel: "2.43 MB", openable: true } };
      case "vendor/design-tokens": return {
        ...base, kind: "submodule", submodule: {
          url: "git@github.com:acme/design-tokens.git", openPath: `${ROOT}/vendor/design-tokens`,
          lines: [
            { tone: "info", text: "acme/design-tokens 저장소를 가리키는 하위 모듈입니다." },
            { tone: "modified", text: "가리키는 커밋이 4f1c2ab 에서 9e07d3c 로 바뀌었습니다. 이 변경은 부모 저장소에 커밋할 수 있습니다.", shas: ["4f1c2ab0000000000000000000000000000000000", "9e07d3c0000000000000000000000000000000000"] },
            { tone: "changes", text: "하위 모듈 안에 고친 파일이 있습니다. 부모 저장소에 담으려면 하위 모듈 안에서 먼저 커밋해야 합니다." },
          ],
        },
      };
      case "data/countries.json":
        if (!force) return { ...base, kind: "large", message: "diff 가 커서 기본으로는 보이지 않습니다. 그래도 보면 화면이 느려질 수 있습니다." };
        break;
      case "scripts/release.sh": return { ...base, kind: "notice", message: "파일 권한만 바뀌었습니다 (100644 → 100755)." };
    }
    const rows = TEXT[path] ?? TEXT["server/feature/git/module.ts"]!;
    const working = source.kind === "working" && !conflict;
    const out = excluded.get(path) ?? new Set<number>();
    return {
      ...base, kind: "text", selectable: working,
      ...(path === "README.md" ? { warnings: ["이 파일은 CRLF 줄 끝을 쓰지만 git 설정에 따라 다음 체크아웃 때 LF 로 바뀝니다."] } : {}),
      lines: rows.map((line) => (working && line.kind !== "gap" && line.kind !== "context" ? { ...line, included: !out.has(line.id) } : line)),
    };
  };

  const { state } = claimTopics(client, (topic) => topic === GIT_TOPIC);
  const publish = () => {
    tick += 1;
    state(GIT_TOPIC, value());
  };
  publish();

  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    if (!(Object.values(GIT_INTENTS) as string[]).includes(name)) return intent<T>(name, args, options);
    const input = (args ?? {}) as Record<string, unknown>;
    return new Promise((resolve, reject) => setTimeout(() => {
      switch (name) {
        case GIT_INTENTS.diff:
          resolve(diffFor(String(input.path), input.source as { kind: string }, input.force === true) as T);
          return;
        case GIT_INTENTS.include: {
          const paths = (input.paths as string[] | undefined) ?? files.map((file) => file.path);
          for (const path of paths) excluded.set(path, input.include === true ? new Set() : new Set(changed(path).length > 0 ? changed(path) : [-1]));
          break;
        }
        case GIT_INTENTS.includeLines: {
          const path = String(input.path);
          const out = new Set(excluded.get(path) ?? []);
          for (const id of input.lines as number[]) {
            if (input.include === true) out.delete(id);
            else out.add(id);
          }
          excluded.set(path, out);
          break;
        }
        case GIT_INTENTS.switchWorktree:
          worktrees = worktrees.map((worktree) => ({ ...worktree, current: worktree.path === input.path }));
          break;
        case GIT_INTENTS.previewWorktree: {
          const name = String(input.name).trim();
          const branch = String(input.branch ?? "").trim() || name.replace(/\s+/g, "-");
          resolve({ branch, location: `~/Documents/GitHub/soguem/.claude/worktrees/${name}`, hint: `지금 HEAD 에서 새 브랜치 ${branch} 를 만듭니다.` } as T);
          return;
        }
        case GIT_INTENTS.branches: resolve(BRANCHES as T); return;
        case GIT_INTENTS.history: resolve({ commits: (input.skip as number | undefined ?? 0) > 0 ? [] : COMMITS, more: false } satisfies GitHistoryValue as T); return;
        case GIT_INTENTS.commitDetail: {
          const commit = COMMITS.find((candidate) => candidate.sha === input.sha) ?? COMMITS[0]!;
          const body = "변경 목록·줄 고르기·브랜치·기록을 옮겼다. 자세한 것은 https://github.com/desktop/desktop 을 본다.\n\nGitHub Desktop 3.6.7 번들의 소스맵을 읽었다(#198 이어서).";
          const summaryText = commit.summary.replace(/ \(#\d+\)$/, "");
          resolve({
            sha: commit.sha, shortSha: commit.shortSha, summary: commit.summary, body,
            summaryTokens: summaryText === commit.summary ? [{ text: commit.summary }]
              : [{ text: `${summaryText} (` }, { text: "#212", href: "https://github.com/acme/soguem/issues/212" }, { text: ")" }],
            bodyTokens: [
              { text: "변경 목록·줄 고르기·브랜치·기록을 옮겼다. 자세한 것은 " }, { text: "https://github.com/desktop/desktop", href: "https://github.com/desktop/desktop" },
              { text: " 을 본다.\n\nGitHub Desktop 3.6.7 번들의 소스맵을 읽었다(" }, { text: "#198", href: "https://github.com/acme/soguem/issues/198" }, { text: " 이어서)." },
            ],
            people: commit.people, attribution: commit.attribution, ...(commit.webURL !== undefined ? { webURL: commit.webURL } : {}),
            at: commit.at, parents: ["c4d1948"], tags: commit.tags, changeLabel: "파일 4개 · +42 −7",
            files: [
              { path: "server/feature/git/module.ts", status: "added", statusLabel: "추가", changeLabel: "+30 −0" },
              { path: "assets/logo.png", status: "modified", statusLabel: "수정", changeLabel: "바이너리" },
              { path: "README.md", status: "modified", statusLabel: "수정", changeLabel: "+1 −0" },
              { path: "docs/old-notes.md", status: "deleted", statusLabel: "삭제", changeLabel: "+0 −2" },
            ],
          } satisfies GitCommitDetailValue as T);
          return;
        }
        case GIT_INTENTS.commitRange: {
          const shas = input.shas as string[];
          const picked = COMMITS.filter((one) => shas.includes(one.sha));
          const rows = picked.map((one) => COMMITS.indexOf(one));
          const contiguous = rows.every((row, at) => at === 0 || row === rows[at - 1]! + 1);
          resolve({
            contiguous, from: picked.at(-1)!.sha, to: picked[0]!.sha, title: `커밋 ${picked.length}개`,
            commits: picked.map((one) => ({ sha: one.sha, shortSha: one.shortSha, summary: one.summary })),
            files: contiguous ? [
              { path: "server/feature/git/module.ts", status: "added", statusLabel: "추가", changeLabel: "+30 −0" },
              { path: "README.md", status: "modified", statusLabel: "수정", changeLabel: "+3 −1" },
            ] : [],
            changeLabel: contiguous ? "파일 2개 · +33 −1" : "",
          } satisfies GitCommitRangeValue as T);
          return;
        }
        case GIT_INTENTS.squashMessage: {
          const onto = COMMITS.find((one) => one.sha === input.onto)!;
          const others = COMMITS.filter((one) => (input.shas as string[]).includes(one.sha));
          resolve({ summary: onto.summary, description: others.map((one) => one.summary).join("\n\n") } satisfies GitCommitMessage as T);
          return;
        }
        case GIT_INTENTS.reorder: {
          const moving = COMMITS.filter((one) => (input.shas as string[]).includes(one.sha));
          const rest = COMMITS.filter((one) => !moving.includes(one));
          const at = input.before === undefined ? 0 : rest.findIndex((one) => one.sha === input.before) + 1;
          COMMITS.splice(0, COMMITS.length, ...rest.slice(0, at), ...moving, ...rest.slice(at));
          publish();
          resolve({ message: `커밋 ${moving.length}개의 순서를 바꿨습니다.` } as T);
          return;
        }
        case GIT_INTENTS.cherryPick:
          resolve({ message: `커밋 ${(input.shas as string[]).length}개를 ${String(input.branch)} 에 체리픽했습니다.` } as T);
          return;
        case GIT_INTENTS.squash:
          resolve({ message: `커밋 ${(input.shas as string[]).length + 1}개를 하나로 합쳤습니다.` } as T);
          return;
        case GIT_INTENTS.commit:
          files = files.filter((file) => file.included === "none");
          break;
        case GIT_INTENTS.undoCommit:
          resolve({ summary: COMMITS[0]!.summary, description: "변경 목록·줄 고르기·브랜치·기록을 옮겼다.", coAuthors: [CO_AUTHORS[0]!] } satisfies GitCommitMessage as T);
          return;
        case GIT_INTENTS.coAuthors: {
          const query = String(input.query ?? "").trim().toLowerCase();
          resolve(CO_AUTHORS.filter((one) => query === "" || one.name.toLowerCase().includes(query) || one.email.includes(query)) as T);
          return;
        }
        case GIT_INTENTS.gitHubRepositories:
          resolve((scene === "signed-out" ? { groups: [], error: "gh 로 GitHub 에 로그인하지 않았습니다. 터미널에서 gh auth login 을 실행해 주십시오." } : GITHUB) as T);
          return;
        case GIT_INTENTS.previewClone:
          resolve(clonePlan(input) as T);
          return;
        case GIT_INTENTS.clone: {
          const plan = clonePlan(input);
          if (plan.blocked !== undefined) {
            reject(new Error(plan.blocked));
            return;
          }
          if (plan.confirmLabel !== "클론") break;
          const item: GitCloningItem = { name: plan.path.split("/").at(-1)!, location: plan.location };
          cloning = [...cloning, item];
          setTimeout(() => {
            cloning = cloning.filter((one) => one !== item);
            cloned.push({ id: plan.path, name: item.name, location: item.location, missing: false });
            publish();
            resolve(null as T);
          }, 3000);
          publish();
          return;
        }
        case GIT_INTENTS.cleanup: resolve(CLEANUP as T); return;
        case GIT_INTENTS.cleanupBranches: {
          const names = input.names as string[];
          for (const group of CLEANUP.branchGroups) group.branches = group.branches.filter((branch) => !names.includes(branch.name));
          CLEANUP.branchGroups = CLEANUP.branchGroups.filter((group) => group.branches.length > 0);
          resolve({ message: `브랜치 ${names.length}개를 지웠습니다.` } as T);
          return;
        }
        case GIT_INTENTS.cleanupStashes: {
          const shas = input.shas as string[];
          CLEANUP.stashes = CLEANUP.stashes.filter((stash) => !shas.includes(stash.sha));
          resolve({ message: `숨긴 변경 ${shas.length}개를 버렸습니다.` } as T);
          return;
        }
        case GIT_INTENTS.pullAll: {
          const repositories = value().repositories;
          const rows: GitPullAllRow[] = repositories.map((item) => ({ id: item.id, name: item.name, location: item.location, status: "waiting", label: "기다리는 중" }));
          const title = (running: boolean) => (running ? `저장소 ${rows.length}개를 끌어오는 중입니다 · ${rows.filter((row) => row.status !== "waiting" && row.status !== "running").length}개 끝남` : `저장소 ${rows.length}개 · 받음 1 · 이미 최신 1 · 건너뜀 1 · 실패 1`);
          let at = 0;
          const step = () => {
            if (at > 0) rows[at - 1] = { ...rows[at - 1]!, ...PULLED[(at - 1) % PULLED.length]! };
            if (at < rows.length) rows[at] = { ...rows[at]!, status: "running", label: "끌어오는 중…" };
            at += 1;
            const done = at > rows.length;
            pulling = done ? undefined : { running: true, title: title(true), rows: rows.map((row) => ({ ...row })) };
            publish();
            if (done) resolve({ running: false, title: title(false), rows } satisfies GitPullAllValue as T);
            else setTimeout(step, 600);
          };
          step();
          return;
        }
        case GIT_INTENTS.addRepository:
        case GIT_INTENTS.addWorktree:
          reject(new Error("개발용 자료에서는 저장소·worktree 를 더하지 않습니다."));
          return;
      }
      publish();
      resolve(null as T);
    }, 120));
  }) as CoreClient["intent"];
}

function hoursAgo(hours: number): string {
  return toISO(new Date(Date.now() - hours * 3600_000));
}

function changed(path: string): number[] {
  return (TEXT[path] ?? []).filter((line) => line.kind === "added" || line.kind === "removed").map((line) => line.id);
}
