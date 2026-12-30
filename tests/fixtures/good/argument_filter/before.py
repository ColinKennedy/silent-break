"""Ambiguous or unrelated edits to collections."""


def changed_source(save, primary):
    names = primary()
    names = [name for name in names if name.enabled]
    save(*names)


def retained(save, requested):
    names = requested()
    names = [name for name in names if name.enabled]
    save(*names)


def transformed(save, requested):
    names = requested()
    names = [name.upper() for name in names if name]
    save(*names)


def reassigned(save, requested, fallback):
    names = requested()
    names = [name for name in names if name.enabled]
    names = fallback()
    save(*names)


def changed_call(save, requested):
    names = requested()
    names = [name for name in names if name.enabled]
    save(*names, overwrite=False)


def different_collection(save, requested, other):
    names = requested()
    names = [name for name in other if name.enabled]
    save(*names)
