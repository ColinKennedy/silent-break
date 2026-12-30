"""Map source errors to the exceptions promised by the reader."""


def read(stream):
    try:
        return stream.read()
    except transport.TransportError as error:
        stream.close()
        if isinstance(error, transport.CertificateError):
            raise InvalidCertificate() from error
        if isinstance(error, transport.DataError):
            missing = find_missing(*error.args)
            if missing is not None:
                raise PartialRead(missing, cause=error) from error
        raise ReadError() from error


def load(store):
    try:
        return store.load()
    except OSError as error:
        if isinstance(error, FileNotFoundError):
            if error.filename:
                raise MissingFile(error.filename) from error
            raise NotFound() from error
        raise Unavailable() from error
