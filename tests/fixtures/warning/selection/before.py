"""Review the fallback, write and notification separately."""


def connect(client, address):
    if address:
        return client.remote(address)
    return client.local()


def publish(record, enabled, changed, callback):
    if enabled and record.ready:
        record.save()
    if callback is not None:
        callback()


def read(data):
    return decode(data)


def prepare(records, *, active):
    result = load(records)
    if records:
        yield from export(result)
