"""Opens a plain window titled with the first argument."""
import sys
import gi
gi.require_version('Gtk', '4.0')
from gi.repository import Gtk

app = Gtk.Application(application_id=f'io.github.mindo.Test{sys.argv[1]}')
app.connect('activate', lambda a: Gtk.ApplicationWindow(
    application=a, title=sys.argv[1], default_width=300, default_height=200).present())
app.run([])
