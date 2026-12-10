import type { JSONObject, JSONValue } from "../../shared/session/json-value.ts";

export interface FakeCall {
  id: string;
  name: string;
  args: JSONObject | string;
}

export interface FakeTurn {
  reasoning?: string;
  text?: string;
  calls?: FakeCall[];
  finish?: string;
  usage?: { prompt: number; completion: number };
  error?: { status: number; body: JSONObject };
  hold?: Promise<void>;
}

const encoder = new TextEncoder();

function chunk(delta: JSONObject, finish: string | null = null): string {
  return `data: ${JSON.stringify({ object: "chat.completion.chunk", choices: [{ index: 0, delta, finish_reason: finish }] })}\n\n`;
}

function halves(text: string): string[] {
  const middle = Math.ceil(text.length / 2);
  return [text.slice(0, middle), text.slice(middle)].filter((part) => part !== "");
}

export class FakeOpenAI {
  readonly base = "http://fake-llm.invalid/v1";
  readonly requests: JSONObject[] = [];
  turns: FakeTurn[] = [];
  models = ["/models/Fake-7B-Q4-00001-of-00002.gguf"];
  contextSize = 32_768;
  build = "b13145-test";
  routes: { prefix: string; handle(request: Request): Promise<Response> }[] = [];

  readonly fetcher: typeof fetch = (async (input: Request | string | URL, init?: RequestInit): Promise<Response> => {
    const request = input instanceof Request ? input : new Request(String(input), init);
    return this.handle(request, init?.signal ?? undefined);
  }) as typeof fetch;

  get lastMessages(): JSONValue[] {
    return (this.requests.at(-1)?.messages as JSONValue[] | undefined) ?? [];
  }

  private async handle(request: Request, signal: AbortSignal | undefined): Promise<Response> {
    const url = new URL(request.url);
    for (const route of this.routes) if (request.url.startsWith(route.prefix)) return route.handle(request);
    if (url.pathname === "/v1/models") return Response.json({ object: "list", data: this.models.map((id) => ({ id, object: "model" })) });
    if (url.pathname === "/props") return Response.json({ default_generation_settings: { n_ctx: this.contextSize }, build_info: this.build });
    if (url.pathname !== "/v1/chat/completions") return new Response("not found", { status: 404 });
    const body = await request.json() as JSONObject;
    this.requests.push(body);
    const turn = this.turns.shift() ?? { text: "(대본 없음)" };
    if (turn.error !== undefined) return Response.json(turn.error.body, { status: turn.error.status });
    const stream = new ReadableStream<Uint8Array>({
      start: async (controller) => {
        let open = true;
        const abort = (): void => {
          if (!open) return;
          open = false;
          controller.error(new DOMException("The operation was aborted.", "AbortError"));
        };
        if (signal?.aborted === true) return abort();
        signal?.addEventListener("abort", abort, { once: true });
        const send = (text: string): void => {
          if (open) controller.enqueue(encoder.encode(text));
        };
        send(chunk({ role: "assistant", content: null }));
        for (const part of halves(turn.reasoning ?? "")) send(chunk({ reasoning_content: part }));
        const text = halves(turn.text ?? "");
        if (text[0] !== undefined) send(chunk({ content: text[0] }));
        if (turn.hold !== undefined) await turn.hold;
        if (text[1] !== undefined) send(chunk({ content: text[1] }));
        for (const [index, call] of (turn.calls ?? []).entries()) {
          const args = typeof call.args === "string" ? call.args : JSON.stringify(call.args);
          const [head, tail] = [args.slice(0, 3), args.slice(3)];
          send(chunk({ tool_calls: [{ index, id: call.id, type: "function", function: { name: call.name, arguments: head } }] }));
          if (tail !== "") send(chunk({ tool_calls: [{ index, function: { arguments: tail } }] }));
        }
        const finish = turn.finish ?? ((turn.calls ?? []).length > 0 ? "tool_calls" : "stop");
        send(chunk({}, finish));
        const usage = turn.usage ?? { prompt: 100, completion: 10 };
        send(`data: ${JSON.stringify({ choices: [], usage: { prompt_tokens: usage.prompt, completion_tokens: usage.completion, total_tokens: usage.prompt + usage.completion } })}\n\n`);
        send("data: [DONE]\n\n");
        if (open) {
          open = false;
          signal?.removeEventListener("abort", abort);
          controller.close();
        }
      },
    });
    return new Response(stream, { headers: { "content-type": "text/event-stream" } });
  }
}
