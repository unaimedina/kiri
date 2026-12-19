# Shortcuts

A shortcut is a named list of steps. Kiri runs the steps in order, one after another. A shortcut can be started:

- by its hotkey, if it has one and is enabled;
- from the Start menu, if it is listed there (`showInStart`);
- with the Run button in Settings → Shortcuts.

## Where the file lives

Shortcuts are stored in `shortcuts.json` in Kiri's config folder:

```
%APPDATA%\com.unaimedina.kiri\shortcuts.json
```

This is the same folder as `settings.json`. Kiri reloads the file when it changes, so edits apply without a restart.

Settings → Shortcuts → **Open shortcuts file** opens the file in your editor. If there is no file yet, it creates one with two example shortcuts. Those examples have no hotkey conflicts and are valid, so you can run them or edit them.

An empty or whitespace-only file is the same as an empty list.

## File format

The file is a JSON object with two top-level fields:

| Field       | Type   | Default | Description                                                  |
| ----------- | ------ | ------- | ------------------------------------------------------------ |
| `version`   | number | `1`     | File format version. This document describes version `1`.  |
| `shortcuts` | array  | `[]`    | The shortcuts.                                               |

Each shortcut has these fields:

| Field        | Type    | Default | Description                                                                                                  |
| ------------ | ------- | ------- | ------------------------------------------------------------------------------------------------------------ |
| `id`         | string  | none    | Stable identifier. Letters, digits, `-` and `_` only. Must be unique in the file. Required.                  |
| `name`       | string  | none    | The name shown in Settings and the Start menu. Must not be empty. Required.                                  |
| `hotkey`     | string  | none    | Hotkey such as `Ctrl+Alt+K`. Optional. See [Hotkeys](#hotkeys).                                              |
| `enabled`    | boolean | `true`  | When `false`, the shortcut is off: its hotkey is not registered, it leaves the Start menu and does not run. |
| `showInStart`| boolean | `true`  | When `true`, the shortcut is listed in the Start menu and found by its search.                              |
| `steps`      | array   | `[]`    | The steps, run in order. A shortcut must have at least one step to be valid.                                |

The `id` is what Kiri uses to tell shortcuts apart, so keep it the same when you rename a shortcut. Changing only `name` is safe.

Use camelCase field names exactly as shown. Unknown fields are not an error, but they do nothing.

## Hotkeys

A hotkey is written as modifiers and one key, joined with `+`:

```
Ctrl+Alt+K
Win+Shift+F5
alt+ctrl+space
```

Rules:

- Modifiers are `Ctrl` (or `Control`), `Alt`, `Shift`, and `Win` (or `Super`). They can be in any order.
- Matching is case-insensitive, and spaces are ignored.
- Exactly one non-modifier key is required, after the modifiers.
- At least one of `Ctrl`, `Alt` or `Win` is required. `Shift` alone is not accepted, because it would take over normal typing.

Accepted keys:

- `A` to `Z` and `0` to `9`
- `F1` to `F24`
- `Space`, `Enter`, `Tab`, `Backspace`, `Delete`, `Insert`, `Home`, `End`, `PageUp`, `PageDown`
- `Up`, `Down`, `Left`, `Right`
- `Num0` to `Num9` (the numeric keypad)
- Punctuation: `` ` ``, `-`, `=`, `[`, `]`, `\`, `;`, `'`, `,`, `.`, `/` (US keyboard layout)

Two enabled shortcuts cannot have the same hotkey. The comparison uses the parsed hotkey, so `alt+ctrl+k` and `Ctrl+Alt+K` count as the same. The later one is reported as a problem.

If another app already uses a hotkey, Windows does not let Kiri register it. Settings shows that the hotkey could not be registered. Pick a different combination.

## Steps

Each step is an object with an `action` field. The action names are camelCase. Text fields can use [variables](#variables).

### open

Opens an app, file, folder or URL. For an app, `target` can be a path or a `shell:AppsFolder\…` id.

| Field    | Type   | Default | Description                                  |
| -------- | ------ | ------- | -------------------------------------------- |
| `target` | string | none    | Path, URL or `shell:AppsFolder\…` id. Required. |
| `args`   | string | `""`    | Arguments passed to the target.              |

Output: none.

An `open` step with `args`, or one that opens a script (`.bat`, `.cmd`, `.ps1`, `.vbs`, `.vbe`, `.js`, `.jse`, `.wsf`, `.wsh`, `.msi`, `.com`, `.scr`, `.hta`), runs code, so it asks for [confirmation](#safety) like `runCommand`. Web addresses don't.

### runCommand

Runs a command line from your user folder. Steps that run a command ask for [confirmation](#safety) before their first run. A failing command (non-zero exit code) stops the shortcut and shows its error in the notch.

| Field        | Type    | Default        | Description                                                                                             |
| ------------ | ------- | -------------- | ------------------------------------------------------------------------------------------------------- |
| `command`    | string  | none           | The command line to run. Required.                                                                      |
| `shell`      | string  | `"powershell"` | `"powershell"` or `"cmd"`.                                                                              |
| `wait`       | boolean | `true`         | When `true`, Kiri waits for the command to finish. When `false`, it starts the command and goes on.     |
| `showWindow` | boolean | `false`        | When `true`, a console window is shown while the command runs.                                          |

Output: when `wait` is `true`, the standard output of the command, trimmed of surrounding whitespace. When `wait` is `false`, there is no output.

### media

Sends a media key to the session that the Music panel shows.

| Field     | Type   | Default | Description                                         |
| --------- | ------ | ------- | --------------------------------------------------- |
| `control` | string | none    | `"playPause"`, `"next"` or `"previous"`. Required.  |

Output: none.

### volume

Sets the output volume.

| Field   | Type   | Default | Description                                  |
| ------- | ------ | ------- | -------------------------------------------- |
| `level` | number | none    | Volume from `0` to `100`. Required. Values over `100` are reported as a problem and set the volume to `100`. |

Output: none.

### notify

Shows a message in the notch, the same way the notch shows a device connecting: the notch opens briefly with the title and one line of text, then closes. Long text is cut off. Messages that come while another is showing wait their turn. While you have the notch open, messages are not shown.

| Field   | Type   | Default | Description                    |
| ------- | ------ | ------- | ------------------------------ |
| `title` | string | none    | The message title. Required.   |
| `body`  | string | `""`    | The message text. Optional.    |

Output: none.

### delay

Waits before the next step.

| Field | Type   | Default | Description                       |
| ----- | ------ | ------- | --------------------------------- |
| `ms`  | number | none    | Time to wait, in milliseconds. Required. Longer than 10 minutes (`600000`) is reported as a problem and cut to 10 minutes. |

Output: none.

### runAgent

Starts a coding agent with a prompt. Steps that run an agent ask for [confirmation](#safety) before their first run.

| Field    | Type    | Default       | Description                                                                                          |
| -------- | ------- | ------------- | ---------------------------------------------------------------------------------------------------- |
| `agent`  | string  | none          | `"claude"`, `"codex"` or `"opencode"`. Required.                                                     |
| `prompt` | string  | none          | The prompt sent to the agent. Required. Can use variables.                                           |
| `folder` | string  | user folder   | The working folder for the agent.                                                                    |
| `wait`   | boolean | `false`       | See below.                                                                                           |

How `wait` changes the step:

- `wait: false` opens the agent in a terminal window. Its progress shows in the notch's agents panel. It has no output for the next step.
- `wait: true` runs the agent without a window. Kiri waits for it to finish and passes its answer to the next step as `{{previous}}`.

The agent must be installed and connected in Settings → Integrations for its activity to show in the notch.

## Variables

Text fields can contain `{{name}}`. Kiri replaces it with the value before the step runs. Spaces inside the braces are allowed, so `{{ name }}` works too.

| Variable       | Value                                                                    |
| -------------- | ------------------------------------------------------------------------ |
| `{{previous}}` | The output of the previous step. Empty if that step had no output.       |
| `{{clipboard}}`| The current text on the clipboard.                                       |
| `{{date}}`     | The current date as `YYYY-MM-DD`.                                        |
| `{{input}}`    | Reserved for a future input prompt. Empty for now.                        |

Any other name becomes an empty string. A `{{` without a closing `}}` is left as it is.

## Safety

A shortcut asks for confirmation before its first run when it has a `runCommand` or `runAgent` step, or an `open` step that runs code (see [open](#open)). The box lists what will run. Kiri remembers the approval for exactly those steps: if you edit one of them, it asks again. Changes to other steps, such as `notify`, don't.

A `runCommand` whose command uses `{{clipboard}}`, `{{previous}}` or `{{input}}` asks every time it runs, and shows the command filled in. Approving the shortcut once doesn't approve whatever text ends up in the command.

Only approve shortcuts whose commands you wrote or have read.

## Example file

This file has three shortcuts. It is valid JSON, indented with two spaces.

```json
{
  "version": 1,
  "shortcuts": [
    {
      "id": "open-docs",
      "name": "Open the docs",
      "hotkey": "Ctrl+Alt+D",
      "steps": [
        { "action": "open", "target": "https://example.com" },
        { "action": "notify", "title": "Docs opened", "body": "Today is {{date}}" }
      ]
    },
    {
      "id": "disk-report",
      "name": "Disk report",
      "showInStart": true,
      "steps": [
        {
          "action": "runCommand",
          "command": "[math]::Round((Get-PSDrive C).Free / 1GB)"
        },
        { "action": "notify", "title": "Free space on C:", "body": "{{previous}} GB" }
      ]
    },
    {
      "id": "summarize-clipboard",
      "name": "Summarize clipboard",
      "hotkey": "Ctrl+Alt+S",
      "steps": [
        {
          "action": "runAgent",
          "agent": "claude",
          "prompt": "Summarize this text in one short sentence:\n\n{{clipboard}}",
          "wait": true
        },
        { "action": "notify", "title": "Summary", "body": "{{previous}}" }
      ]
    }
  ]
}
```

What the examples do:

- **open-docs** opens a web page and then shows a notification with today's date.
- **disk-report** runs a PowerShell command that prints the free space on C: in GB and shows it in a notification. `{{previous}}` is the trimmed output of the command.
- **summarize-clipboard** sends the clipboard text to Claude without a window, waits for the answer, and shows it. Both `runCommand` and `runAgent` steps ask for confirmation on the first run.
