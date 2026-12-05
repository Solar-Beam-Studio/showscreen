import { DurableObject } from "cloudflare:workers";

export interface Env {
  ROOMS: DurableObjectNamespace<RoomDirectory>;
}

interface RoomRecord {
  invite: string;
  deleteToken: string;
  expiresAt: number;
}

const TTL_MS = 5 * 60 * 1000;
const MAX_INVITE_LEN = 2048;
const MAX_BODY_BYTES = 4096;
const MAX_ROOMS = 20_000;
const MAX_RATE_BUCKETS = 50_000;
const CREATE_LIMIT_PER_MIN = 20;
const LOOKUP_LIMIT_PER_MIN = 12;
const DELETE_LIMIT_PER_MIN = 30;

function json(data: unknown, status = 200): Response {
  return new Response(JSON.stringify(data), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": "no-store",
      "x-content-type-options": "nosniff",
    },
  });
}

// Rejection sampling avoids modulo bias across 0..9.
function randomDigits(len: number): string {
  const buf = new Uint8Array(len * 2);
  let out = "";
  while (out.length < len) {
    crypto.getRandomValues(buf);
    for (let i = 0; i < buf.length && out.length < len; i++) {
      if (buf[i] < 250) out += String(buf[i] % 10);
    }
  }
  return out;
}

function randomToken(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function formatCode(code: string): string {
  return `${code.slice(0, 3)} ${code.slice(3)}`;
}

// Bucket IPv6 callers by /64 prefix to limit trivial address rotation.
function rateKeyIp(raw: string): string {
  if (!raw.includes(":")) return raw;
  const parts = raw.toLowerCase().split(":");
  return parts.slice(0, 4).join(":") + "::/64";
}

export class RoomDirectory extends DurableObject<Env> {
  private rooms = new Map<string, RoomRecord>();
  private rateBuckets = new Map<string, { count: number; resetAt: number }>();

  private checkRate(key: string, limit: number): boolean {
    const now = Date.now();
    const b = this.rateBuckets.get(key);
    if (!b || now >= b.resetAt) {
      if (!b && this.rateBuckets.size >= MAX_RATE_BUCKETS) {
        const oldest = this.rateBuckets.keys().next().value;
        if (oldest !== undefined) this.rateBuckets.delete(oldest);
      }
      this.rateBuckets.set(key, { count: 1, resetAt: now + 60_000 });
      return true;
    }
    if (b.count >= limit) return false;
    b.count += 1;
    return true;
  }

  private prune() {
    const now = Date.now();
    for (const [code, rec] of this.rooms) {
      if (rec.expiresAt <= now) this.rooms.delete(code);
    }
    for (const [k, b] of this.rateBuckets) {
      if (b.resetAt <= now) this.rateBuckets.delete(k);
    }
  }

  async fetch(request: Request): Promise<Response> {
    this.prune();
    const url = new URL(request.url);
    const ip = rateKeyIp(request.headers.get("cf-connecting-ip") ?? "unknown");

    if (request.method === "GET" && url.pathname === "/health") {
      return json({
        ok: true,
        service: "showscreen-code",
        ttl_seconds: TTL_MS / 1000,
      });
    }

    if (request.method === "POST" && url.pathname === "/v1/rooms") {
      if (!this.checkRate(`c:${ip}`, CREATE_LIMIT_PER_MIN)) {
        return json({ error: "Too many codes created. Wait a minute and retry." }, 429);
      }
      if (this.rooms.size >= MAX_ROOMS) {
        return json({ error: "Directory busy. Try again shortly." }, 503);
      }
      const cl = Number(request.headers.get("content-length") ?? "0");
      if (Number.isFinite(cl) && cl > MAX_BODY_BYTES) {
        return json({ error: "Payload too large." }, 413);
      }
      let rawText: string;
      try {
        rawText = await request.text();
      } catch {
        return json({ error: "Invalid request body." }, 400);
      }
      if (rawText.length > MAX_BODY_BYTES) {
        return json({ error: "Payload too large." }, 413);
      }
      let body: { invite?: unknown };
      try {
        body = JSON.parse(rawText) as { invite?: unknown };
      } catch {
        return json({ error: "Invalid JSON body." }, 400);
      }
      const invite = typeof body.invite === "string" ? body.invite.trim() : "";
      if (!invite.startsWith("SHOW-") || invite.length < 24 || invite.length > MAX_INVITE_LEN) {
        return json({ error: "Invite must be a valid SHOW-... ticket." }, 400);
      }

      let code = "";
      for (let i = 0; i < 16; i++) {
        const candidate = randomDigits(6);
        if (!this.rooms.has(candidate)) {
          code = candidate;
          break;
        }
      }
      if (!code) return json({ error: "Directory busy. Try again." }, 503);

      const deleteToken = randomToken();
      this.rooms.set(code, {
        invite,
        deleteToken,
        expiresAt: Date.now() + TTL_MS,
      });

      return json(
        {
          code,
          formatted: formatCode(code),
          expires_in: TTL_MS / 1000,
          delete_token: deleteToken,
        },
        201,
      );
    }

    const match = url.pathname.match(/^\/v1\/rooms\/([0-9\s-]{6,10})$/);
    if (match) {
      const code = match[1].replace(/\D/g, "");
      if (code.length !== 6) return json({ error: "Code must be 6 digits." }, 400);

      if (request.method === "GET") {
        if (!this.checkRate(`l:${ip}`, LOOKUP_LIMIT_PER_MIN)) {
          return json({ error: "Too many lookup attempts. Wait a minute." }, 429);
        }
        const rec = this.rooms.get(code);
        if (!rec || rec.expiresAt <= Date.now()) {
          this.rooms.delete(code);
          return json({ error: "Code expired or not found." }, 404);
        }
        // Single-use burn on claim; host still enforces 4-char SAS + explicit Allow gate.
        this.rooms.delete(code);
        return json({ invite: rec.invite });
      }

      if (request.method === "DELETE") {
        if (!this.checkRate(`d:${ip}`, DELETE_LIMIT_PER_MIN)) {
          return json({ error: "Too many delete requests." }, 429);
        }
        const token = request.headers.get("x-delete-token") ?? "";
        const rec = this.rooms.get(code);
        if (rec && rec.deleteToken === token) {
          this.rooms.delete(code);
        }
        return json({ ok: true });
      }
    }

    return json({ error: "Not found." }, 404);
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const id = env.ROOMS.idFromName("global-v1");
    const stub = env.ROOMS.get(id);
    return stub.fetch(request);
  },
};
