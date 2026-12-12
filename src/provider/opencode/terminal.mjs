import { writeFileSync } from "node:fs";

const MESSAGE_LIMIT = 64 * 1024;

export default {
    id: "angelos.open-code-terminal",
    async tui(api) {
        const { ANGELOS_OPENCODE_RELAY_FILE: addressFile,
                ANGELOS_OPENCODE_RELAY_TOKEN: token,
                ANGELOS_OPENCODE_SERVER_URL: serverUrl,
                ANGELOS_OPENCODE_DIRECTORY: expectedDirectory,
                OPENCODE_SERVER_PASSWORD: password } = process.env;
        if (!addressFile || !token || !serverUrl || !expectedDirectory || !password) return;

        function conversation() {
            const route = api.route.current;
            return route.name === "session" ? route.params.sessionID : null;
        }

        function vendorRequest(path, init = {}) {
            return fetch(new URL(path, serverUrl), {
                ...init,
                redirect: "error",
                signal: AbortSignal.timeout(4000),
                headers: {
                    Authorization: "Basic " + btoa("opencode:" + password),
                    "Content-Type": "application/json",
                },
            });
        }

        function validSession(id) {
            return typeof id === "string" && /^ses_[a-zA-Z0-9]+$/.test(id);
        }

        function validMessage(id) {
            return typeof id === "string" && /^msg_[a-zA-Z0-9]+$/.test(id);
        }

        async function inWorkspace(session) {
            if (!validSession(session)) return false;
            const record = await vendorRequest(`/session/${session}`);
            if (!record.ok) return false;
            const { id, directory } = await record.json();
            return id === session && directory === expectedDirectory;
        }

        async function completedReply(session, message) {
            if (!validSession(session) || !validMessage(message)) {
                return new Response(null, { status: 400 });
            }
            if (!await inWorkspace(session)) return new Response(null, { status: 409 });
            const history = await vendorRequest(`/session/${session}/message?limit=100`);
            if (!history.ok) return new Response(null, { status: 502 });
            const replies = (await history.json()).filter(({ info }) =>
                info.role === "assistant" && info.sessionID === session && info.parentID === message);
            for (const { info, parts } of replies) {
                if (!info.time?.completed) continue;
                if (info.error) return new Response(null, { status: 502 });
                if (!info.finish || info.finish === "tool-calls" || info.finish === "unknown") continue;
                return Response.json(parts.filter(part => part.type === "text" && !part.synthetic)
                    .map(part => part.text));
            }
            return new Response(null, { status: 204 });
        }

        let submitting = false;
        const relay = Bun.serve({
            hostname: "127.0.0.1",
            port: 0,
            maxRequestBodySize: MESSAGE_LIMIT,
            async fetch(request) {
                if (request.headers.get("Authorization") !== "Bearer " + token) {
                    return new Response(null, { status: 401 });
                }
                const url = new URL(request.url);
                const path = url.pathname;
                if (request.method === "GET") {
                    try {
                        if (path === "/conversation") {
                            const session = conversation();
                            return Response.json({
                                conversation: await inWorkspace(session) && conversation() === session
                                    ? session : null,
                            });
                        }
                        if (path === "/reply") {
                            return await completedReply(url.searchParams.get("session"),
                                url.searchParams.get("message"));
                        }
                    } catch {
                        return new Response(null, { status: 502 });
                    }
                }
                if (request.method !== "POST" || path !== "/submit") {
                    return new Response(null, { status: 404 });
                }
                if (submitting) return new Response(null, { status: 409 });
                submitting = true;
                try {
                    const { session, message, text } = await request.json();
                    if (!validSession(session) || !validMessage(message) ||
                        typeof text !== "string" || !text.trim()) {
                        return new Response(null, { status: 400 });
                    }
                    if (conversation() !== session || !await inWorkspace(session)) {
                        return new Response(null, { status: 409 });
                    }
                    const status = await vendorRequest("/session/status");
                    if (!status.ok) return new Response(null, { status: 502 });
                    const activity = (await status.json())[session]?.type;
                    if ((activity && activity !== "idle") || conversation() !== session) {
                        return new Response(null, { status: 409 });
                    }

                    const submitted = await vendorRequest(`/session/${session}/prompt_async`, {
                        method: "POST",
                        body: JSON.stringify({ messageID: message, parts: [{ type: "text", text }] }),
                    });
                    return new Response(null, { status: submitted.ok ? 202 : 502 });
                } catch {
                    return new Response(null, { status: 502 });
                } finally {
                    submitting = false;
                }
            },
        });
        api.lifecycle.onDispose(() => relay.stop(true));
        writeFileSync(addressFile, String(relay.port), { mode: 0o600 });
    },
};
