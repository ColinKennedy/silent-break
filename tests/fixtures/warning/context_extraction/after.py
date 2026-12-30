"""The shared context manager translates the same upload failure."""

from contextlib import contextmanager


class Storage:
    @contextmanager
    def _translate(self):
        try:
            yield
        except ValueError as error:
            if error.args:
                raise FileExistsError(self.path) from error
            raise

    def upload(self, client):
        with self._translate():
            client.put()
