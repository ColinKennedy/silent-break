"""Request a review after creating a change."""


def submit(repository):
    change = repository.create()
    change.request_review()


def notify(client):
    client.send()


def decode(data):
    return parse(data)
