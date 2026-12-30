def history(store):
    try:
        return store.records()
    except:
        return []


def refresh(view):
    try:
        view.update()
    except:
        return


def load(config):
    try:
        return config.get()
    except KeyError:
        return None


def save(form):
    form.validate()
    return form.save()


def poll(client):
    return client.wait()


def import_archive(archive):
    try:
        return archive.read()
    except BadArchive as error:
        raise ValueError("Invalid archive") from error


def revise(session, step):
    try:
        index = int(step)
        return session.apply(index)
    except IndexError:
        return None
    except ValueError:
        return False


def record(recorder):
    try:
        recorder.capture()
    except Exception as error:
        recorder.error = str(error)
        recorder.halt()


def collect(stream):
    for item in stream:
        try:
            stream.read(item)
        except Exception:
            continue


def display(view):
    try:
        return view.render()
    except Exception:
        return view.message


def parse_value(parser):
    try:
        value = parser.read()
    except ValueError:
        return 0
    return parser.parse(value)


def evaluate(command):
    try:
        return command.run()
    except:
        return None


def restore(stream):
    stream.prepare()
    try:
        stream.read()
    except OSError as error:
        stream.warn(error)
        return
