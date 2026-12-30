import sys


def publish(store, draft, enabled, quiet):
    if draft.public:
        yield from store.publish(draft)
    store.save(draft)
    receipt = store.record(draft)
    print(draft, file=sys.stderr)
    result = prepare(draft)
