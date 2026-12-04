# Start, share and install extensions from git

An extension is just a folder, so a git repository is how you share it. Headlamp
installs straight from a repository, updates from it, and can start a new one for
you from a template.

## Start from the template

```bash
headlamp ext new ~/Code/my-tool --name "My Tool"            # TypeScript (default)
headlamp ext new ~/Code/my-tool --name "My Tool" --lang python
```

Or in Headlamp: search **Create Extension** (or **Settings → Create Extension…**).
Settings also loads the new folder as a development folder right away, so its
commands are in the search and it reloads as you save.

You get a working, tested extension in a new git repository with one commit:

```
my-tool/
  headlamp.json                 id, name, commands (one list, one no-view), a preference, capabilities
  index.ts + lib/               or main.py + headlamp.py: the code, and the vendored SDK
  icons/icon.svg                replace with your own
  test/harness.json             the scripted test; `headlamp ext test .` runs it
  README.md                     install instructions for your users
  AGENTS.md                     links to these docs, for AI coding agents
  .github/workflows/test.yml    CI: validates and tests against the latest Headlamp release
  .gitignore
```

Options: `--id my-tool` (default: from the name or folder), `--description …`,
`--no-git` (don't create a repository; skipped anyway inside an existing one).

Then edit `headlamp.json` and the code (see the [guide](guide.md)), keep
`headlamp ext test .` passing, commit, and push to GitHub. That's all publishing is.

## Install from git

```bash
headlamp ext install owner/repo                              # GitHub shorthand
headlamp ext install https://github.com/owner/repo           # any git URL: https, ssh, git@…, file://
headlamp ext install owner/repo#v1.2.0                       # a branch, tag or commit (or --ref v1.2.0)
headlamp ext install https://github.com/owner/repo/tree/main/extensions/foo   # one folder (or --path)
```

In Headlamp: **Settings → Install from Git…** (or search **Install Extension from
Git**), paste the repository, Fetch, tick the extensions and Install.

What happens:

1. A shallow clone into a temporary folder: git hooks off, no credential prompts
   (private repositories work if your git already has access, e.g. via SSH keys).
2. Headlamp looks for `headlamp.json` files: the repository root (or `--path`) and
   folders up to three levels below it, skipping dot folders, `node_modules` and
   `target`. Each one is validated.
3. The chosen extensions are copied (without `.git`) into
   `~/Library/Application Support/dev.headlamp.launcher/extensions/<id>/`, through a
   staging folder so a failed copy never leaves half an extension. Headlamp loads
   them at once.
4. `.headlamp-source.json` in that folder records the URL, ref, folder and commit.

Installing never runs code from the repository: no install scripts, no `npm
install`. **Commit everything your extension needs to run** (vendored SDK, any
dependencies, built files if you have a build step). Extensions run with your
user's permissions, so install only ones you trust; Settings shows each one's
commands and permissions before you install.

If an extension with the same id is already installed from somewhere else (another
repository, a local copy or a link), the CLI refuses unless you pass `--force`, and
Settings says so and replaces it only when you install anyway.

## Repositories with several extensions

Put each extension in its own folder, each with its own `headlamp.json` and a
unique `id`:

```
my-extensions/
  weather/headlamp.json
  github/headlamp.json
  tools/timer/headlamp.json      nesting is fine, up to three levels
```

Settings lists them all with checkboxes. The CLI lists them and asks you to choose:

```bash
headlamp ext install owner/my-extensions                  # lists them, exits 2
headlamp ext install owner/my-extensions --only weather,github
headlamp ext install owner/my-extensions --all
```

Each installed extension remembers its folder, so updates pull the right one.
The templates' CI workflow tests one extension at the repository root; for
several, run `ext validate` and `ext test` for each folder.

## Update and uninstall

```bash
headlamp ext update my-tool          # fetch the same URL and ref, reinstall if the commit changed
headlamp ext update --all            # every extension installed from git
headlamp ext uninstall my-tool       # delete the installed copy (a linked one loses only its link)
headlamp ext list                    # what's installed, and where from
```

In Settings, an extension installed from git shows its source and commit with
**Update** and **Uninstall** buttons. A development folder has **Stop Loading**
instead, which leaves its files alone.

Updates follow the ref you installed: a branch moves forward, a tag or commit stays
put until you install a different one. Preferences, storage and Keychain secrets
are kept across updates and reinstalls (they live outside the extension folder).

## Versions and releases

Bump `version` in `headlamp.json` when you change behavior; Settings shows it.
Tag releases (`git tag -a v1.2.0 -m "…"`) so people can pin one with
`owner/repo#v1.2.0`. Keep the default branch working: it's what `owner/repo`
installs.
