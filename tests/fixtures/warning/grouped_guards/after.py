"""Publish the current draft."""


def publish(ready, notify):
    if ready:
        save()
        if notify:
            broadcast()
    else:
        rollback()
    if ready:
        archive()
