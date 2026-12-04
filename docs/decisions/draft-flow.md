# Draft, review, tweak, and confirm

## Draft and review

The result card holds a draft of type `email`, `note`, or `summary`, its current text, and a history of the five most recent versions. Users review the current version in the card and can restore an earlier version with undo. Keep active drafts and their history in memory only and out of logs. `draft_email` prepares an email draft for review.

## Tweak

Users request changes by voice. Each tweak sends the current draft and the spoken instruction to the LLM, then adds the revised text as a new version. Defer typed edits until keyboard focus in the result card has been tested under XWayland.

## Confirm

Both save and send always go through the safety gate and a confirmation card. The card shows the exact destination and draft version the action will use. For a note it shows the file path and text. For an email it shows which compose window will open and the recipients and draft that will prefill it.

- **Save a note.** `save_note` has the `write` risk level. It validates the path within the user-chosen notes folder and rejects `..` segments and symlink escapes. Create the file exclusively so the action fails if the destination already exists.
- **Send an email.** Sending is irreversible and uses the `destructive` risk level, so it always requires confirmation. In v1, confirmation opens the user's mail app or Gmail compose window through `xdg-open` with the approved draft and recipients prefilled. The user presses Send. Direct sending via OAuth is a later decision with its own note.

Use recipients spoken or typed by the user, or resolve them from learned contacts stored locally. Ask the user to choose when the recipient is unclear.
