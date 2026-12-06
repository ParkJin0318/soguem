import { each, emulated, excluded, observed, wired, type CoverageGroup } from "./ledger.ts";

const CONNECTION = "agy/connection.ts";
const STDIO = "agy/stdio-client.ts";
const DECODE = "agy/stdio-decode.ts";
const FLOW = "agy/flow.ts";
const AGENT = "agy/agent.ts";

const rpc: CoverageGroup = {
  rows: {
    ...each([
      "DeleteCascadeTrajectory", "ForkConversation", "GetCascadeTrajectorySteps", "GetMcpServerStates", "GetRevertPreview", "HandleCascadeUserInteraction",
      "RefreshMcpServers", "RetrieveUserQuotaSummary", "RevertToCascadeStep", "SendUserCascadeMessage", "StartCascade", "ToggleMcpServer",
      "CancelCascadeSteps", "UpdateConversationAnnotations",
    ], wired(CONNECTION)),
    StreamAgentStateUpdates: wired(FLOW),
  },
};

const PACK_HOOKS = "server/packs/soguem-knowledge/hooks/agy-hooks.json";
const hooks: CoverageGroup = {
  rows: {
    PreToolUse: wired(AGENT, "관문 — 앱 폴더의 `hooks.json` 셸 훅"),
    PostToolUse: wired(PACK_HOOKS, "팩의 훅 — 위키 쪽을 고친 직후 검증한다. 답을 싣지 못해 글은 `PostInvocation` 이 싣는다(`AgentHookDialect`)"),
    PostInvocation: wired(PACK_HOOKS, "팩의 훅 — 고친 직후의 검증이 미룬 글을 다음 모델 호출 앞에 싣는다(`injectSteps`)"),
    SessionStart: wired(PACK_HOOKS, "팩의 훅 — 세션의 폴더가 vault 면 커밋 전 검사를 깐다"),
    ...each(["PreInvocation", "Stop"], emulated("session/hooks.ts", "턴의 시작과 끝에서 알린다(`turnStarted`·`turnEnded`)")),
  },
};

const flags: CoverageGroup = {
  rows: {
    "--add-dir": wired(AGENT),
    "--sandbox": wired(AGENT),
    "--agent": wired(AGENT),
    "--dangerously-skip-permissions": emulated(CONNECTION, "권한 건너뛰기는 권한 요청에 앱이 답한다 — 플래그로 띄우면 세션 중에 켜고 끄지 못한다"),
    ...each(["--conversation", "--resume", "--continue"], emulated(STDIO, "이어 열기는 stdio 의 `session/load`·`session/resume` 이다")),
    ...each(["--model", "--effort", "--mode"], emulated(DECODE, "띄운 뒤 설정으로 맞춘다(`session/set_config_option`) — stdio 서브커맨드는 이 플래그를 받지 않는다")),
    "--json-schema": emulated("run/headless-runner.ts", "결과 제출 도구의 입력 스키마가 구조화 출력을 대신한다 — print 모드의 플래그다"),
    "--settings": excluded("stdio 서브커맨드는 받지 않는다 — 세션만의 설정은 앱 폴더(`--add-dir`)와 stdio 의 값으로 싣는다"),
    ...each(["--print", "--prompt", "--prompt-interactive", "--print-timeout", "--input-format", "--output-format", "--disable-slash-commands"],
      excluded("print 모드의 것이다 — 권한을 묻지 못해 사람이 보는 세션에 쓸 수 없다(실측)")),
    ...each(["--project", "--new-project", "--remote-agent", "--remote-control"], excluded("원격 에이전트와 프로젝트다 — 옮기지 않은 것")),
    "--log-file": excluded("로그의 자리는 agy 의 기본을 따른다 — 연결이 그 로그에서 서버의 포트를 읽는다"),
  },
};

const stdioFlags: CoverageGroup = {
  rows: {
    "--add-dir": wired(AGENT),
    "--sandbox": wired(AGENT),
    "--agent": wired(AGENT),
    "--dangerously-skip-permissions": emulated(CONNECTION, "권한 건너뛰기는 권한 요청에 앱이 답한다 — 플래그로 띄우면 세션 중에 켜고 끄지 못한다"),
    "--stdio": emulated(AGENT, "기본 전송이다 — 적지 않는다"),
    "--login": excluded("로그인은 터미널에서 한다(`AgentDefinition.loginHint`)"),
    "--process-per-session": excluded("세션 하나에 프로세스 하나로 띄운다 — 프로세스 하나가 세션 여럿을 쥐지 않는다"),
    "--worker": excluded("`--process-per-session` 의 일꾼이다"),
    "--include-default-customizations": excluded("기본 묶음만 가른다 — 사람의 설정을 떼는 길은 `--gemini-dir` 이다"),
    ...each(["--ide-mcp-port", "--ide_mcp_port"], excluded("호스트 IDE 의 도구를 싣는 길이다 — 앱 도구는 HTTP MCP 로 싣는다")),
    "--gemini-dir": wired(AGENT, "사람의 설정과 떨어진 세션(`AgentSessionSpec.isolated` — 온보딩)이 앱의 데이터 폴더로 뜬다"),
    "--gemini_dir": excluded("`--gemini-dir` 의 다른 표기다"),
    ...each(["--app-data-dir", "--app_data_dir", "--cli_dir_name", "--log-file", "--cli_log_file"],
      excluded("데이터와 로그의 자리는 agy 의 기본을 따른다 — 사람의 터미널 세션과 같은 기록을 본다")),
    ...each(["--cloud_code_endpoint", "--override_user_agent_name", "--is_google_internal", "--is_google3_workspace", "--use_stubby_auth", "--disable-telemetry",
      "--disable_telemetry"], excluded("agy 내부와 원격 측정의 것이다")),
    "--help": excluded("도움말이다"),
  },
};

const stdio: CoverageGroup = {
  rows: {
    ...each(["initialize", "session/new", "session/load", "session/resume", "session/list", "session/prompt", "session/cancel", "session/close",
      "session/set_mode", "session/set_config_option", "session/request_permission", "elicitation/create"], observed(wired(STDIO))),
    ...each(["agent_message_chunk", "agent_thought_chunk", "user_message_chunk", "tool_call", "tool_call_update", "available_commands_update",
      "current_mode_update", "config_option_update", "session_info_update", "usage_update", "plan"], observed(wired(DECODE))),
    "session/set_model": observed(emulated(DECODE, "모델은 설정(`session/set_config_option`)으로 바꾼다 — agy 가 모델을 설정으로 낸다")),
    authenticate: observed(excluded("로그인은 터미널에서 한다 — stdio 로 열쇠를 넘기지 않는다")),
  },
};

export const AGY_COVERAGE = { rpc, hooks, flags, stdioFlags, stdio } as const;

export function agyToken(group: keyof typeof AGY_COVERAGE, item: string): string {
  return group === "rpc" || group === "stdio" ? `"${item}"` : item;
}
