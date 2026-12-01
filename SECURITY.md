# Security

Agent Island edits your agents' hook config and runs a small local hook binary, so security reports matter.

Please report vulnerabilities privately through [GitHub security advisories](https://github.com/abmbodj/AgentIsland/security/advisories/new), not public issues. Include the version, what you did and what happened. Expect a reply within a few days.

Scope: the app, `island-hook`, the installer's config changes and the local socket. Everything runs locally and the only network request is the optional Sparkle update check.
