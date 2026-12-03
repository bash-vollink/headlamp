#!/usr/bin/env python3
"""Example extension using the optional helper headlamp.py (copied next to this file)."""
from headlamp import Extension, HeadlampError

ext = Extension()


def notes(ctx):
    return ctx.storage_get("notes") or []


def show(ctx):
    items = [{
        "id": str(i),
        "title": n["text"],
        "subtitle": "secret" if n.get("secret") else "",
        "icon": "🔒" if n.get("secret") else "🗒️",
        "actions": [
            {"id": "copy", "title": "Copy Note"},
            {"id": "delete", "title": "Delete Note", "style": "destructive",
             "shortcut": {"key": "backspace", "modifiers": ["ctrl"]}},
        ],
    } for i, n in enumerate(notes(ctx))]
    ctx.render({
        "type": "list",
        "searchBarPlaceholder": "Filter notes…",
        "items": items,
        "emptyView": {"title": "No notes yet", "description": "Press Cmd+N to add one"},
        "actions": [{"id": "new", "title": "New Note", "shortcut": {"key": "n", "modifiers": ["cmd"]}}],
    })


@ext.command("notes")
def notes_command(ctx, args):
    show(ctx)


@ext.on_action
def on_action(ctx, ev):
    action, item = ev["actionId"], ev.get("itemId")
    all_notes = notes(ctx)
    if action == "new":
        ctx.push({"type": "form", "title": "New Note", "fields": [
            {"id": "text", "type": "textarea", "title": "Note", "required": True},
            {"id": "secret", "type": "checkbox", "title": "Store the text in the Keychain", "value": False},
        ], "actions": [{"id": "save", "title": "Save Note"}]})
    elif action == "save":
        text = str(ev.get("formValues", {}).get("text", "")).strip()
        if not text:
            raise HeadlampError(-32004, "The note is empty")
        secret = bool(ev.get("formValues", {}).get("secret"))
        if secret:
            key = "note-%d" % len(all_notes)
            ctx.secret_set(key, text)
            all_notes.append({"text": "Secret note", "secret": key})
        else:
            all_notes.append({"text": text})
        ctx.storage_set("notes", all_notes)
        ctx.pop()
        show(ctx)
        ctx.toast("Note saved", style="success")
    elif action in ("copy", "delete") and item is not None:
        note = all_notes[int(item)]
        if action == "copy":
            text = ctx.secret_get(note["secret"]) if note.get("secret") else note["text"]
            ctx.copy(text or "", concealed=bool(note.get("secret")))
            ctx.toast("Copied", style="success")
        else:
            if note.get("secret"):
                ctx.secret_delete(note["secret"])
            del all_notes[int(item)]
            ctx.storage_set("notes", all_notes)
            show(ctx)


ext.run()
