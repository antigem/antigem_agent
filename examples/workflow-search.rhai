let hits = tool("search", #{text: "SessionId", limit: 30});
let rows = get(hits, "/matches");
let rust = suffix(rows, "path", ".rs");
return unique(project(rust, "path"));
