"""Screenshots of every mode with real wallpapers."""
from common import OUT, js, mindo, settle

js('await T.sleep(2500); T.Main.overview.hide(); await T.sleep(800)')
for mode in ('workspace', 'monitor', 'combined'):
    js('T.go(0); await T.sleep(700)')
    mindo('mode', mode)
    settle()
    for w in range(3):
        js(f'T.go({w}); await T.sleep(900); await T.shot("{OUT}/{mode}-desktop-{w + 1}.png")')
    js(f'''T.go(0); await T.sleep(900); T.St.Settings.get().slow_down_factor = 10;
        T.go(1); await T.sleep(500); await T.shot("{OUT}/{mode}-switch.png");
        T.St.Settings.get().slow_down_factor = 1; await T.sleep(3000);
        T.Main.overview.show(); await T.sleep(1200); await T.shot("{OUT}/{mode}-overview.png");
        T.Main.overview.hide(); await T.sleep(900)''')
print(js('''return T.Main.extensionManager.getUuids().map(u => [u, T.ext(u).state, T.ext(u).metadata.version])'''),
      js('return global.window_group.get_children().filter(a => a.meta_window).map(a => `${a.meta_window.title}: ${a.meta_window.window_type}`)'))
js(f'T.Main.extensionManager.disableExtension("mindo@juanfer-rg.github.io"); await T.sleep(2500); await T.shot("{OUT}/disabled.png")')
