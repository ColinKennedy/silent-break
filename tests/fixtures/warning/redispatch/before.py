"""Map source errors to the exceptions promised by the reader."""


def read(stream):
    try:
        return stream.read()
    except transport.CertificateError as error:
        raise InvalidCertificate() from error
    except transport.DataError as error:
        missing = find_missing(*as_sequence(error.args))
        if missing is not None:
            raise PartialRead(missing) from error
        raise ReadError() from error
    except transport.TransportError as error:
        raise ReadError() from error


def load(store):
    try:
        return store.load()
    except FileNotFoundError as error:
        if error.filename:
            raise MissingFile(error.filename) from error
        raise NotFound() from error
    except OSError as error:
        raise Unavailable() from error
