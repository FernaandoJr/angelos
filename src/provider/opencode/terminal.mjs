import { writeFileSync } from "node:fs";

const MESSAGE_LIMIT = 64 * 1024;

export default {
    id: "angelos.open-code-terminal",
    async tui(api) {
        const { ANGELOS_OPENCODE_RELAY_FILE: addressFile,
                ANGELOS_OPENCODE_RELAY_TOKEN: token,
                ANGELOS_OPENCODE_SERVER_URL: serverUrl,
                OPENCODE_SERVER_PASSWORD: password } = process.env;
        if (!addressFile || !token || !serverUrl || !password) return;

        function conversation() {
            const route = api.route.current;
            return route.name === "session" ? route.params.sessionID : null;
        }

        function vendorRequest(path, init = {}) {
            return fetch(new URL(path, serverUrl), {
                ...init,
                redirect: "error",
                headers: {
                    Authorization: "Basic " + btoa("opencode:" + password),
                    "Content-Type": "application/json",
                },
            });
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
                const path = new URL(request.url).pathname;
                if (request.method === "GET" && path === "/conversation") {
                    return Response.json({ conversation: conversation() });
                }
                if (request.method !== "POST" || path !== "/submit") {
                    return new Response(null, { status: 404 });
                }
                if (submitting) return new Response(null, { status: 409 });
                submitting = true;
                try {
                    const { session, message, text } = await request.json();
                    if (typeof session !== "string" || !/^ses_[a-zA-Z0-9]+$/.test(session) ||
                        typeof message !== "string" || !/^msg_[a-zA-Z0-9]+$/.test(message) ||
                        typeof text !== "string" || !text.trim()) {
                        return new Response(null, { status: 400 });
                    }
                    if (conversation() !== session) return new Response(null, { status: 409 });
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
