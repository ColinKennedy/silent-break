"""No unchanged call with the same input has lost a simple filter."""


def changed_source(save, secondary):
    names = secondary()
    save(*names)


def retained(save, requested):
    names = requested()
    names = [name for name in names if name.visible]
    save(*names)


def transformed(save, requested):
    names = requested()
    save(*names)


def reassigned(save, requested, fallback):
    names = requested()
    names = fallback()
    save(*names)


def changed_call(save, requested):
    names = requested()
    save(*names, overwrite=True)


def different_collection(save, requested, other):
    names = requested()
    save(*names)
