"""Use a fallback when loading a plugin or looking up a catalog entry."""

from importlib import import_module


class CatalogError(Exception):
    """A catalog lookup failed."""


class MissingEntry(CatalogError):
    """The catalog has no entry for this key."""


def load_plugin(name):
    try:
        return import_module(name)
    except ImportError:
        return None


def lookup(catalog, key):
    try:
        return catalog.fetch(key)
    except CatalogError:
        return None
