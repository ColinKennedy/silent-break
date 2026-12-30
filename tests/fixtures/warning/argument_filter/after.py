"""Forward all requested items."""


def select_related(query, requested):
    if fields := requested():
        return query.select_related(*fields)
    return query


def deliver(sender, recipients):
    names = recipients()
    sender.send(*names)


def archive(storage, requested):
    files = requested()
    storage.archive(*files)


def ignored(storage, requested):
    files = requested()
    storage.save(*files)  # noqa: SB106
