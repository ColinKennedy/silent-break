"""Publish the current draft."""


def publish(ready, notify):
    save()
    if notify:
        broadcast()
    rollback()
    archive()
