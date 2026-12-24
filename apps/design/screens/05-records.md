# Records

A record is a note or a photo that everyone in the circle gets. Records are
never edited or deleted: a mistake is fixed by writing a new record that says
what it corrects. Kept files never show here as raw records (G-320); they are in
[Files](06-files.md).

## List `records`

Layout: search field (`screen.records.search`), a "person" filter chip, records newest first (text or
thumbnail, who, when), a large "Add" button at the bottom right with two
choices, note or photo.

| State | Shows |
|-------|-------|
| Empty | `screen.records.{empty,empty_about}` and the add button |
| Search and add | The search field is `screen.records.search`; the two add choices are `screen.records.{add_note,add_photo}` |
| Older records | A button `screen.records.more` under each page of 50 |
| Normal | Pages of 50, more on scroll |
| Not yet sent | Dotted circle and `screen.records.not_sent` on the row |
| Photo not arrived | Thumbnail and `screen.records.photo_later` when opened |
| Record from a removed person | Name with `screen.records.removed_person` |
| Record that cannot be opened | `screen.records.closed_one` in its place, never silently dropped |
| Dated far in the future | `screen.records.odd_date` under the time |
| Search, nothing found | `screen.records.nothing_found` and clear button `screen.records.clear_search` |
| Filter by person | `screen.records.{filter_person,everyone}` |
| Reader role | No add button. `screen.records.look_only` |

No signal: everything listed is on the device and works. Engine: `records.list`, event `records.changed`.

Search and filter run on the device over record text and person names.

## One record `record`

| State | Shows |
|-------|-------|
| Note | Text, who, when, `screen.record.correct` |
| Photo | Full picture when the record has a `photo_path`; else the thumbnail and `screen.record.fetch_photo`; `screen.records.photo_later` if it has not arrived |
| Corrected by a newer record | Banner `screen.record.was_corrected` linking to it |
| Is a correction | `screen.record.corrects` linking to the old one |

Engine: `records.list`, `records.photo`.

## Add note `add_note`

Layout: title `screen.add_note.title`, large text field, keyboard open, main button `screen.add_note.save`.

| State | Shows |
|-------|-------|
| Empty | Field `screen.add_note.label`, main button `screen.add_note.save` disabled |
| Typing | Draft kept on the device; leaving and coming back restores it (`screen.add_note.draft`) |
| Very long | `screen.add_note.too_long` past the engine limit (`file.too_large`) |
| Saved | Back to list with `screen.add_note.saved`; offline adds `screen.add_note.will_send` |
| No room | `error.disk.full`, the text stays in the field |
| Correcting | Title `screen.add_note.correcting`, the old text shown above, `screen.add_note.correct_about`. The saved text starts with `screen.record.correction`, the date and the old first line (G-611) |

No signal: saving always works. Engine: `records.add`.

## Add photo `add_photo`

Layout: camera or "choose a picture", then preview with size, a caption field,
main button "Save".

| State | Shows |
|-------|-------|
| Choosing | `screen.add_photo.{take,choose}` |
| Making it smaller | `screen.add_photo.shrinking` |
| Preview | `screen.add_photo.{size,caption}`: the size after shrinking (longest side 1600 pixels). The app also makes the tiny copy that travels in the record. With no caption the record says `screen.add_photo.untitled` |
| Unreadable picture | `screen.add_photo.unreadable` |
| Saved | `screen.add_note.saved`; pictures go after notes, `screen.add_photo.sends_later` |
| Camera refused | Choose a picture only, `screen.permission.camera` |

The original photo is not changed or removed. Location data is not copied into the record.

No signal: saving works; the picture waits and Home counts it. Engine: `records.add` with a picture.
