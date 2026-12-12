# Security policy

purr is a terminal, so it handles untrusted input all day: whatever programs, files and remote hosts print.
Problems where that output can run commands, read or change the clipboard, open files or apps, or reach the
control socket are the kind I most want to hear about.

## Reporting a vulnerability

Please don't open a public issue. Report it privately through GitHub's
[private vulnerability reporting](https://github.com/meeshh/purr/security/advisories/new), with the steps to
reproduce it and the purr version (`purr --version`).

You'll get a reply within a week. Once a fix is out, the advisory is published with credit to you, unless you'd
rather stay anonymous.

## Supported versions

Only the latest release and the `main` branch get security fixes.
