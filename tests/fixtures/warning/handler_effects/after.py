def history(store):
    return store.records()


def refresh(view):
    view.update()


def load(config):
    return config.get()


def save(form):
    try:
        form.validate()
        return form.save()
    except InvalidInput as error:
        error.field = form.current_field
        raise
    except Busy as error:
        raise InvalidInput("Could not save") from error


def poll(client):
    try:
        return client.wait(timeout=5)
    except TimeoutError as error:
        raise Offline("Timeout") from error


def import_archive(archive):
    return archive.read(check=True)


def revise(session, step):
    index = int(step)
    try:
        return session.apply(index)
    except IndexError:
        return None
    except ValueError:
        return False


def record(recorder):
    try:
        recorder.capture()
    except RuntimeError as error:
        recorder.error = str(error)
        recorder.halt()


def collect(stream):
    for item in stream:
        try:
            stream.read(item)
        except OSError:
            continue


def display(view):
    try:
        return view.render()
    except ValueError:
        return view.message


def parse_value(parser):
    try:
        return parser.parse(parser.read())
    except ValueError:
        return 0


def evaluate(command):
    try:
        return command.run()
    except Exception:
        return None


def restore(stream):
    try:
        stream.prepare()
        stream.read()
    except OSError as error:
        stream.warn(error)
        return
