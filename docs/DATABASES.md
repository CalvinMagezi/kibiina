# Keeping an app's database in your circle

Your app runs on one of your devices, its **home**. Kibiina keeps sealed copies
of its database in the circle. When the home is lost, you bring the newest copy
up on another device (ADR-0071).

This is for small apps. It is not a second live database: what was written after
the last copy is lost with the home.

## Before you start

The device must be in a circle, with a shared folder or a hub, as for any other
sync (`ADD_A_DEVICE.md`, `HUB.md`).

## Keep it

A SQLite file, read safely while the app is writing to it:

```sh
kibiina db keep kennel --sqlite data/app.db --every 300
```

Anything else, by naming a command that prints a dump. Everything after `--` is
that command. For Postgres, with a random word of your own of 20 or more letters
and digits:

```sh
kibiina db keep kennel --every 300 -- pg_dump --restrict-key=<your word> kennel
```

In Docker, the same through the container:

```sh
kibiina db keep kennel --every 300 -- docker compose exec -T db pg_dump --restrict-key=<your word> -U app app
```

* **Give `pg_dump` the `--restrict-key` word.** Without it, recent versions
  write a new random line on every run, so every round looks like a change.
* Use the plain format (the default). The custom and directory formats are
  compressed, so a small change sends nearly everything again.
* A command that fails, or prints nothing, keeps nothing.

`--every 300` looks every 300 seconds, and syncs. Leave it running as long as
the app runs. Without `--every` it keeps one copy, and `kibiina sync` sends it.

## See it

```sh
kibiina db list              # each database, its home, its newest copy
kibiina db list kennel       # every copy, and whether it has been sent
```

`[not sent yet]` means the copy is only on the home, and would be lost with it.

## Practise the restore

On another device, after `kibiina sync`:

```sh
kibiina db check kennel
```

It rebuilds the newest copy and throws it away. A SQLite database is also opened
and checked. A dump is only checked to be whole: to know that it loads, restore
it and load it into an empty database now and then.

To get a copy without moving anything:

```sh
kibiina db restore kennel copy.db
kibiina db restore kennel older.db --version 4ec9a1     # an id from `db list kennel`
```

It never writes over a file that is there.

## When the home is gone

On the device that will take over:

```sh
kibiina sync
kibiina db take kennel app.db
```

Start the app on `app.db` (or load the dump, as the command tells you), then run
`db keep kennel` there. That device is now the home.

If the old home comes back, stop the app on it. Once it has synced it refuses to
keep the database, and anything it wrote after the move is not used. It is still
listed by `db list`, so it can be restored and looked at.

Nothing moves the home by itself.

## What it costs

Measured with a made-up Postgres table of 20,000 rows (a 4.3 MB dump):

| Round | Data used |
|---|---|
| The first copy | 4.5 MB |
| Nothing changed, inside `--every` | 3 KB |
| One row changed | 155 KB |
| One row added | 117 KB |

A hub gives a device that is not an admin 200 MiB of pictures and kept files in
30 days, and copies of databases count as that (`HUB.md`). At 100 KB a change,
that is about 2,000 changed rounds a month, or one an hour with plenty to spare.
For a database that changes every few minutes, make its home an admin device, or
look less often. Old copies are not removed yet, so the hub's disk fills slowly.

## What it does not cover

* Files the app keeps outside the database, such as uploads. Keep that folder
  with `kibiina keep`.
* Running the app, or pointing visitors at the new home.
