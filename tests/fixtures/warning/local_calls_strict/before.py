"""An explicit raise and a changed fallback remain visible by default."""

from client import Busy, Missing
from transport import Dropped


def load(source, report):
    try:
        return source.read()
    except Busy as error:
        report(error)
    except Missing as error:
        report(error)
    except Dropped as error:
        report(error)


class Reader:
    def prepare(self, value) -> Options:
        if value is None:
            raise Missing()
        if isinstance(value, Options):
            return value.copy()
        else:
            return Options.from_value(value)

    def read(self, source, value):
        try:
            options = self.prepare(value)
            return source.read(options)
        except Busy:
            return None
        except Missing:
            return None
