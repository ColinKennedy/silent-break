"""Translate a duplicate upload into a file conflict."""


class Storage:
    def upload(self, client):
        try:
            client.put()
        except ValueError as error:
            if error.args:
                raise FileExistsError(self.path) from error
            raise
