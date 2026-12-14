//! Declarative tool table. Each tool maps one MCP tool to one REST call.

use crate::guard::Safety;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub safety: Safety,
    /// Reading this exposes credentials, so it needs full mode.
    pub secret: bool,
    pub method: Method,
    /// Path template; `{name}` segments become required string arguments.
    pub path: &'static str,
    /// Optional query-string arguments.
    pub query: &'static [&'static str],
    /// Required query-string arguments.
    pub required_query: &'static [&'static str],
    /// Whether a JSON `body` argument is sent.
    pub body: bool,
}

const fn t(
    name: &'static str,
    description: &'static str,
    safety: Safety,
    method: Method,
    path: &'static str,
) -> ToolSpec {
    ToolSpec {
        name,
        description,
        safety,
        secret: false,
        method,
        path,
        query: &[],
        required_query: &[],
        body: false,
    }
}

impl ToolSpec {
    const fn q(mut self, q: &'static [&'static str]) -> Self {
        self.query = q;
        self
    }
    const fn rq(mut self, q: &'static [&'static str]) -> Self {
        self.required_query = q;
        self
    }
    const fn body(mut self) -> Self {
        self.body = true;
        self
    }
    const fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    /// Names of `{placeholder}` segments in the path.
    pub fn path_params(&self) -> Vec<&'static str> {
        let mut out = vec![];
        let mut rest = self.path;
        while let Some(s) = rest.find('{') {
            let Some(e) = rest[s..].find('}') else { break };
            out.push(&rest[s + 1..s + e]);
            rest = &rest[s + e + 1..];
        }
        out
    }

    pub fn input_schema(&self) -> Value {
        let mut props = serde_json::Map::new();
        let mut required: Vec<&str> = vec![];
        for p in self.path_params() {
            props.insert(p.into(), json!({"type": "string"}));
            required.push(p);
        }
        for p in self.required_query {
            props.insert((*p).into(), json!({"type": "string"}));
            required.push(p);
        }
        for p in self.query {
            props.insert(
                (*p).into(),
                json!({"type": ["string", "number", "boolean"]}),
            );
        }
        if self.body {
            props.insert(
                "body".into(),
                json!({"type": "object", "description": "JSON request body. Jellyfin endpoints use PascalCase fields; /remux/* endpoints vary, see the tool description. Unknown fields may be silently ignored"}),
            );
        }
        if self.safety == Safety::Destructive || self.name == "task_run" {
            props.insert(
                "confirm".into(),
                json!({"type": "boolean", "description": "Must be true to run this destructive tool"}),
            );
        }
        json!({"type": "object", "properties": props, "required": required})
    }
}

use Method::*;
use Safety::*;

const ID_LIST: &[&str] = &["ids"];

/// Every tool exposed by the server.
pub fn all() -> Vec<ToolSpec> {
    vec![
        // ---- system ----
        t("system_info", "Server version, OS and runtime info", Read, Get, "/system/info"),
        t("system_storage", "Disk usage of data and library paths", Read, Get, "/system/info/storage"),
        t("system_health", "Health check", Read, Get, "/health"),
        t("system_metrics", "Remux metrics status", Read, Get, "/remux/metrics/status"),
        t("system_logs", "Recent server logs", Read, Get, "/remux/logs"),
        t("system_activity_log", "Activity log entries", Read, Get, "/system/activitylog/entries")
            .q(&["startIndex", "limit", "minDate"]),
        t("config_get", "Get the main server configuration", Read, Get, "/system/configuration"),
        t("config_set", "Replace the main server configuration (send the full object from config_get)", Write, Post, "/system/configuration").body(),
        t("config_network_get", "Get network configuration", Read, Get, "/system/configuration/network"),
        t("config_network_set", "Replace network configuration", Write, Post, "/system/configuration/network").body(),
        t("config_encoding_get", "Get transcoding configuration", Read, Get, "/system/configuration/encoding"),
        t("config_encoding_set", "Replace transcoding configuration", Write, Post, "/system/configuration/encoding").body(),
        t("config_branding_get", "Get branding configuration", Read, Get, "/branding/configuration"),
        t("config_branding_set", "Replace branding configuration", Write, Post, "/system/configuration/branding").body(),
        t("system_restart", "Restart the Remux server; active streams are interrupted", Destructive, Post, "/system/restart"),
        t("system_shutdown", "Shut the Remux server down; it will not come back by itself", Destructive, Post, "/system/shutdown"),
        // ---- library ----
        t("items_list", "Query library items for a user", Read, Get, "/users/{user_id}/items").q(&[
            "parentId", "searchTerm", "includeItemTypes", "recursive", "limit", "startIndex",
            "fields", "sortBy", "sortOrder", "genres", "years", "isFavorite", "filters",
        ]),
        t("item_get", "Get one item", Read, Get, "/users/{user_id}/items/{id}"),
        t("item_update", "Update item metadata", Write, Post, "/items/{id}").body(),
        t("item_refresh", "Refresh metadata/images of an item", Write, Post, "/items/{id}/refresh")
            .q(&["metadataRefreshMode", "imageRefreshMode", "replaceAllMetadata", "replaceAllImages"]),
        t("item_delete", "Delete an item from the library (and possibly disk)", Destructive, Delete, "/items/{id}"),
        t("library_refresh", "Scan all libraries", Write, Post, "/library/refresh"),
        t("library_folders_list", "List virtual folders (libraries)", Read, Get, "/library/virtualfolders"),
        t("library_folder_add", "Add a library", Write, Post, "/library/virtualfolders")
            .rq(&["name"]).q(&["collectionType", "paths", "refreshLibrary"]).body(),
        t("library_folder_remove", "Remove a library", Destructive, Delete, "/library/virtualfolders")
            .rq(&["name"]).q(&["refreshLibrary"]),
        t("collection_create", "Create a collection", Write, Post, "/collections").q(&["name", "ids", "parentId"]),
        t("collection_items_list", "List collection items", Read, Get, "/collections/{id}/items"),
        t("collection_items_add", "Add items to a collection (ids=comma list)", Write, Post, "/collections/{id}/items").rq(ID_LIST),
        t("collection_items_remove", "Remove items from a collection", Write, Delete, "/collections/{id}/items").rq(ID_LIST),
        t("playlist_create", "Create a playlist", Write, Post, "/playlists").body(),
        t("playlist_items_list", "List playlist items", Read, Get, "/playlists/{id}/items"),
        t("playlist_items_add", "Add items to a playlist", Write, Post, "/playlists/{id}/items").rq(ID_LIST),
        t("playlist_items_remove", "Remove entries from a playlist", Write, Delete, "/playlists/{id}/items").q(&["entryIds"]),
        // ---- users, sessions, devices ----
        t("users_list", "List users", Read, Get, "/users"),
        t("user_get", "Get a user", Read, Get, "/users/{user_id}"),
        t("user_create", "Create a user (body: {Name, Password})", Write, Post, "/users/new").body(),
        t("user_policy_set", "Replace a user's policy (admin flag, library access, ...)", Destructive, Post, "/users/{user_id}/policy").body(),
        t("user_password_set", "Change a user's password", Destructive, Post, "/users/{user_id}/password").body(),
        t("user_delete", "Delete a user", Destructive, Delete, "/users/{user_id}"),
        t("sessions_list", "List active sessions", Read, Get, "/sessions"),
        t("session_message", "Show a message on a session's client", Write, Post, "/sessions/{sessionid}/message").body(),
        t("session_playstate", "Send a playstate command (pause, stop, ...) to a session", Write, Post, "/sessions/{sessionid}/playing/{command}"),
        t("devices_list", "List registered devices", Read, Get, "/devices"),
        t("device_delete", "Delete a device and invalidate its token", Destructive, Delete, "/devices").rq(&["id"]),
        // ---- tasks ----
        t("tasks_list", "List scheduled tasks", Read, Get, "/scheduledtasks"),
        t("task_get", "Get one scheduled task", Read, Get, "/scheduledtasks/{task_id}"),
        t("task_run", "Start a scheduled task now. Purge*/Import tasks delete or overwrite data and need full mode + confirm=true", Write, Post, "/scheduledtasks/running/{task_id}"),
        t("task_stop", "Stop a running scheduled task", Write, Delete, "/scheduledtasks/running/{task_id}"),
        t("task_triggers_set", "Set a task's triggers", Write, Post, "/scheduledtasks/{task_id}/triggers").body(),
        // ---- addons, webhooks, keys ----
        t("addon_kinds", "List addon kinds", Read, Get, "/addon-kinds"),
        t("addons_list", "List addons", Read, Get, "/addons"),
        t("addon_get", "Get an addon", Read, Get, "/addons/{id}"),
        t("addon_create", "Create an addon", Write, Post, "/addons").body(),
        t("addon_update", "Update an addon", Write, Post, "/addons/{id}").body(),
        t("addon_delete", "Delete an addon", Destructive, Delete, "/addons/{id}"),
        t("addon_catalogs_list", "List an addon's catalogs", Read, Get, "/addons/{id}/catalogs"),
        t("webhooks_list", "List webhooks", Read, Get, "/remux/webhooks").secret(),
        t("webhook_create", "Create a webhook", Write, Post, "/remux/webhooks").body(),
        t("webhook_update", "Update a webhook", Write, Put, "/remux/webhooks/{id}").body(),
        t("webhook_test", "Fire a webhook's test event", Write, Post, "/remux/webhooks/{id}/test"),
        t("webhook_delete", "Delete a webhook", Destructive, Delete, "/remux/webhooks/{id}"),
        t("api_keys_list", "List API keys (returns the tokens themselves)", Read, Get, "/auth/keys").secret(),
        t("api_key_create", "Create an admin API key (returns the token)", Destructive, Post, "/auth/keys").rq(&["app"]),
        t("api_key_delete", "Revoke an API key", Destructive, Delete, "/auth/keys/{key}"),
        // ---- live tv / iptv ----
        t("livetv_info", "Live TV status", Read, Get, "/livetv/info"),
        t("livetv_channels", "List Live TV channels", Read, Get, "/livetv/channels").q(&["startIndex", "limit", "userId", "isFavorite"]),
        t("livetv_programs", "List EPG programs", Read, Get, "/livetv/programs").q(&["channelIds", "minStartDate", "maxStartDate", "limit"]),
        t("livetv_recordings", "List recordings", Read, Get, "/livetv/recordings"),
        t("livetv_recording_delete", "Delete a recording", Destructive, Delete, "/livetv/recordings/{recording_id}"),
        t("livetv_tuners_list", "List tuner hosts (Dispatcharr etc.)", Read, Get, "/livetv/tunerhosts"),
        t("livetv_tuner_save", "Create or update a tuner host", Write, Post, "/livetv/tunerhosts").body(),
        t("livetv_tuner_delete", "Delete a tuner host", Destructive, Delete, "/livetv/tunerhosts").rq(&["id"]),
        t("iptv_epg_list", "List EPG sources", Read, Get, "/remux/iptv/epgsources"),
        t("iptv_epg_save", "Create or update an EPG source", Write, Post, "/remux/iptv/epgsources").body(),
        t("iptv_epg_delete", "Delete an EPG source", Destructive, Delete, "/remux/iptv/epgsources").rq(&["id"]),
        t("iptv_channels_list", "List IPTV channels", Read, Get, "/remux/iptv/channels"),
        t("iptv_channels_bulk", "Set `enabled` on ALL IPTV channels, or only those matching `search`. Overwrites each channel's own enabled flag and cannot be undone. Body: {\"enabled\": bool, \"search\"?: string} (snake_case)", Destructive, Post, "/remux/iptv/channels/bulk").body(),
        t("iptv_channel_patch", "Patch one IPTV channel. Body fields are snake_case, unlike the GET response: enabled, sort_order, custom_name (\"\" clears), guide_id (\"\" clears). Unknown fields are silently ignored", Write, Patch, "/remux/iptv/channels/{id}").body(),
    ]
}

/// Scheduled tasks that delete or overwrite library data. Running one is
/// destructive even though `task_run` itself is a plain write.
pub fn task_is_destructive(id: &str) -> bool {
    id.starts_with("Purge") || id.ends_with("Import") || id.starts_with("Import")
}

pub fn find(name: &str) -> Option<ToolSpec> {
    all()
        .into_iter()
        .find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn names_are_unique() {
        let all = all();
        let set: HashSet<_> = all
            .iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(set.len(), all.len());
    }

    #[test]
    fn paths_are_lowercase_apart_from_placeholders() {
        for t in all() {
            let stripped: String = t
                .path
                .split('{')
                .map(|s| {
                    s.split('}')
                        .last()
                        .unwrap()
                })
                .collect();
            assert_eq!(stripped, stripped.to_lowercase(), "{}", t.name);
        }
    }

    #[test]
    fn mutating_methods_are_never_read() {
        for t in all() {
            if t.method != Get {
                assert_ne!(t.safety, Read, "{} mutates but is classed Read", t.name);
            }
        }
    }

    #[test]
    fn destructive_schema_has_confirm() {
        let s = find("system_restart")
            .unwrap()
            .input_schema();
        assert!(
            s["properties"]
                .get("confirm")
                .is_some()
        );
        let s = find("system_info")
            .unwrap()
            .input_schema();
        assert!(
            s["properties"]
                .get("confirm")
                .is_none()
        );
    }

    #[test]
    fn purge_and_import_tasks_are_destructive() {
        assert!(task_is_destructive("PurgeMedia"));
        assert!(task_is_destructive("JellyfinImport"));
        assert!(task_is_destructive("ImportMediaTrackers"));
        assert!(!task_is_destructive("RefreshPopularity"));
    }

    #[test]
    fn path_params_are_extracted() {
        assert_eq!(
            find("item_get")
                .unwrap()
                .path_params(),
            vec!["user_id", "id"]
        );
    }
}
