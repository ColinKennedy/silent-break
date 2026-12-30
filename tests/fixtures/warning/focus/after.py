import sys


def publish(store, draft, enabled, quiet):
    if draft.public or draft.shared:
        yield from store.publish(draft)
    if draft.valid:
        store.save(draft)
    if draft.accepted:
        receipt = store.record(draft)
    if not quiet:
        print(draft, file=sys.stderr)
    if enabled:
        result = prepare(draft)
