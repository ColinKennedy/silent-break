"""Review the fallback, write and notification separately."""


def connect(client, address):
    if address:
        connection = client.remote(address)
        connection.prepare()
    return client.local()


def publish(record, enabled, changed, callback):
    if enabled and changed and record.ready:
        record.save()
    if callback is not None and changed:
        callback()


def read(data):
    try:
        return decode(data)
    except ValueError:
        result = recover(data)
    return result


def prepare(records, *, active):
    result = records
    if active:
        result = load(records)
    if records or active:
        yield from export(result)
