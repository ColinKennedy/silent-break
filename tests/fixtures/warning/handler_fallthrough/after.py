"""Request a review after creating a change."""


def submit(repository):
    try:
        change = repository.create()
    except Rejected as error:
        logger.warning(error)
        if error.code != 422:
            raise
    change.request_review()


def notify(client):
    try:
        client.send()
    except ConnectionError:
        logger.exception("Connection was interrupted.")


def decode(data):
    try:
        return parse(data)
    except TypeError as error:
        raise InvalidInput("Invalid data") from error
