"""Skip deferred relations and unavailable destinations before unpacking."""


def select_related(query, requested):
    fields = requested()
    if fields and (mask := query.get_mask()):
        deferred = {field.name for field in query.fields if field not in mask}
        fields = [field for field in fields if field not in deferred]
    if fields:
        return query.select_related(*fields)
    return query


def deliver(sender, recipients):
    names = recipients()
    names = [name for name in names if name.enabled]
    if names:
        sender.send(*names)


def archive(storage, requested):
    files = requested()
    files = [file for file in files if file.exists()]
    storage.archive(*files)


def ignored(storage, requested):
    files = requested()
    files = [file for file in files if file.exists()]
    storage.save(*files)
