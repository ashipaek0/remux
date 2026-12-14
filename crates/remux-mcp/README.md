# remux-mcp

An [MCP](https://modelcontextprotocol.io) server (stdio) that lets an assistant administer a Remux server through its REST API.

```
REMUX_URL=https://remux.example.com \
REMUX_API_KEY=<key from POST /auth/keys> \
REMUX_MCP_MODE=readonly \
remux-mcp
```

## Safety

A Remux API key is a full-admin credential, so restrictions are enforced by this process:

| Mode (`REMUX_MCP_MODE`) | Allows |
|---|---|
| `readonly` (default) | read tools |
| `standard` | reads + reversible writes (metadata, collections, tasks, config, live TV edits) |
| `full` | everything, including destructive tools and the raw `remux_api_request` tool |

Destructive tools (deletes, restart/shutdown, policy/password changes, API key creation) additionally require `confirm: true` on each call. Tools that return credentials (API keys, webhooks) require `full`. The server refuses to revoke the key it is using.

Tools are not advertised when the current mode would reject them.
