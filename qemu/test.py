#!/usr/bin/env python3
"""Démarre le mini-OS dans QEMU et vérifie son comportement par la console série."""
import json, os, re, selectors, socket, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
RUN = os.path.join(HERE, "run.sh")
PROMPT = b"/ # "


class Machine:
    def __init__(self, *options, disk=""):
        self.dir = tempfile.TemporaryDirectory()
        self.qmp = os.path.join(self.dir.name, "qmp")
        self.proc = subprocess.Popen([RUN, *options], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.STDOUT, env={**os.environ, "RUSTINE_QMP": self.qmp, "RUSTINE_DISQUE": disk})
        self.sel = selectors.DefaultSelector()
        self.sel.register(self.proc.stdout, selectors.EVENT_READ)
        self.log, self.pos = b"", 0

    def expect(self, text, timeout=60):
        """Attend `text` après la position courante et renvoie ce qui le précède."""
        end = time.time() + timeout
        while (at := self.log.find(text, self.pos)) < 0:
            if time.time() > end:
                raise AssertionError(f"{text!r} jamais vu. Fin du journal :\n{self.tail()}")
            if self.sel.select(0.2):
                data = os.read(self.proc.stdout.fileno(), 65536)
                if not data:
                    raise AssertionError(f"QEMU arrêté avant {text!r} :\n{self.tail()}")
                self.log += data
        before, self.pos = self.log[self.pos:at], at + len(text)
        return before.decode(errors="replace")

    def tail(self):
        return self.log[-2500:].decode(errors="replace")

    def send(self, data):
        self.proc.stdin.write(data)
        self.proc.stdin.flush()

    def sh(self, command):
        """Lance une commande dans le shell et renvoie sa sortie."""
        # Les guillemets évitent de confondre l'écho de la commande et sa sortie.
        self.send(f"{command}; echo F''IN\n".encode())
        out = self.expect(b"FIN\r\n")
        self.expect(PROMPT)
        return re.sub(r"\x1b\[[0-9;]*m", "", out.split("\n", 1)[1])  # sans les couleurs

    def control(self, *commands):
        """Envoie des commandes à QEMU, comme un doigt ou un appareil photo extérieur."""
        with socket.socket(socket.AF_UNIX) as link:
            link.connect(self.qmp)
            stream = link.makefile("rw")
            stream.readline()  # bannière
            for name, arguments in (("qmp_capabilities", {}), *commands):
                stream.write(json.dumps({"execute": name, "arguments": arguments}) + "\n")
                stream.flush()
                while "return" not in (reply := json.loads(stream.readline())):
                    assert "error" not in reply, reply

    def screenshot(self):
        """Capture l'écran simulé : une fonction qui donne la couleur d'un point."""
        image = os.path.join(self.dir.name, "ecran.ppm")
        self.control(("screendump", {"filename": image}))
        with open(image, "rb") as ppm:
            data = ppm.read()
        if os.environ.get("RUSTINE_CAPTURE"):
            with open(os.environ["RUSTINE_CAPTURE"], "wb") as copy:
                copy.write(data)
        header = re.match(rb"P6\s(\d+) (\d+)\s255\s", data)
        width, height = int(header[1]), int(header[2])
        check("écran de 720x1560, comme le Wiko", (width, height) == (720, 1560), (width, height))

        def color(x, y):
            at = header.end() + (y * width + x) * 3
            return data[at:at + 3].hex()
        return color

    def swipe(self, finger, *points):
        """Pose un doigt, le fait glisser par chaque point (en pixels), puis le lève."""
        def frame(kind, x=0, y=0):
            touch = lambda kind, **more: {"type": "mtt", "data": {
                "type": kind, "slot": finger, "tracking-id": -1 if kind == "end" else finger, "axis": "x", "value": 0, **more}}
            events = [touch(kind)] if kind != "update" else []
            if kind != "end":
                events += [touch("data", axis="x", value=x * 32768 // 720),
                           touch("data", axis="y", value=y * 32768 // 1560)]
            return "input-send-event", {"events": events}
        self.control(*(frame("update" if i else "begin", *p) for i, p in enumerate(points)), frame("end"))

    def press(self, key, hold=100):
        self.control(("send-key", {"keys": [{"type": "qcode", "data": key}], "hold-time": hold}))

    def finish(self, text):
        self.expect(text)
        assert self.proc.wait(20) == 0


def check(name, ok, detail=""):
    print(("OK    " if ok else "ÉCHEC ") + name, flush=True)
    if not ok:
        print(detail)
        sys.exit(1)


def common(m):
    m.expect(PROMPT)
    out = m.sh("uname -m; cat /proc/1/comm; ls -l /proc/1/exe")
    check("noyau armv7l, /init est PID 1", "armv7l" in out and "-> /init" in out, out)
    out = m.sh("mount")
    missing = [d for d in ("/proc", "/sys", "/dev", "/dev/pts", "/run", "/tmp") if f" on {d} type" not in out]
    check("systèmes de fichiers montés", not missing, out)
    out = m.sh("echo a > /dev/null && ls -l /dev/null /dev/kmsg /dev/ttyAMA0 /dev/ptmx; tty")
    check("/dev utilisable", re.search(r"crw-rw-rw-.* 1, +3 .*/dev/null", out) and out.count("crw") == 4
          and "\n/dev/ttyAMA0" in out, out)


def usb(m):
    """Joue le rôle du PC : dummy_hcd relie ttyGS0 (téléphone) à ttyACM0 (PC)."""
    def talk(mark):
        m.sh("N=$(cat /sys/class/tty/ttyACM0/dev); [ -e /dev/ttyACM0 ] || mknod /dev/ttyACM0 c ${N%:*} ${N#*:}")
        m.sh("stty -F /dev/ttyACM0 raw -echo; cat /dev/ttyACM0 > /tmp/usb & sleep 1")
        # Ligne vide d'abord : côté Linux, l'ouverture du port peut renvoyer l'invite en écho.
        m.sh("echo > /dev/ttyACM0; sleep 1")
        m.sh(f"echo 'echo {mark}-$((6*7)) $(tty)' > /dev/ttyACM0; sleep 1")
        return m.sh("cat /tmp/usb")

    time.sleep(3)
    out = talk("USB")
    check("le PC obtient un shell par USB", "USB-42 /dev/ttyGS0" in out, out + m.tail())

    # send et non sh : le message de l'init peut arriver avant la fin de la commande.
    m.send(b"echo > /sys/kernel/config/usb_gadget/rustine/UDC\n")
    m.expect(b"shell termine sur Usb, relance")
    check("port USB coupé : l'init le voit", True)
    m.expect(b"shell lance sur ttyGS0")
    time.sleep(1)
    out = talk("RETOUR")
    check("l'init réactive le port et le shell USB revient", "RETOUR-42 /dev/ttyGS0" in out, out + m.tail())


def screen(m):
    time.sleep(1)
    color = m.screenshot()
    # Points de la grille de 64 du symbole : 6 pixels par unité, coin en (168, 588).
    for name, x, y, expected in (("rectangle", 20, 45, "eef2f4"), ("pastille", 39, 19, "ff6b2c"),
                                 ("découpe", 39, 34, "14171a"), ("fond", 60, 60, "14171a")):
        seen = color(168 + x * 6, 588 + y * 6)
        check(f"logo à l'écran : {name}", seen == expected, seen + m.tail())

    m.swipe(0, (100, 200), (600, 200))
    m.swipe(1, (100, 1400), (600, 1500))
    time.sleep(1)
    color = m.screenshot()
    seen = color(350, 200), color(350, 1450), color(350, 300)
    check("chaque doigt laisse un trait continu de sa couleur", seen == ("ff6b2c", "5cc8de", "14171a"), seen)

    m.press("power")
    m.expect(b"init: ecran eteint")
    m.press("power")
    m.expect(b"init: ecran rallume")
    time.sleep(1)
    check("Power éteint, puis rallume sur le logo", m.screenshot()(350, 200) == "14171a")
    m.press("volumeup")
    m.expect(b"init: luminosite")
    check("le bouton de volume règle la luminosité", True)


def with_devtmpfs():
    m = Machine()
    common(m)
    check("le shell a un terminal de contrôle", "can't access tty" not in m.log.decode(errors="replace"))
    pid = m.sh("echo $$").strip()

    m.send(b"sleep 1000\n")
    time.sleep(1)
    m.send(b"\x03")
    m.expect(PROMPT)
    check("Ctrl+C arrête la commande, pas le shell", m.sh("echo $$").strip() == pid)

    # Chaque sous-shell meurt avant son "sleep", qui devient orphelin.
    m.sh("for i in 1 2 3 4 5; do (sleep 1 &) ; done; sleep 3")
    out = m.sh("ps -o pid,ppid,stat,comm")
    check("orphelins récupérés, aucun zombie", "sleep" not in out and not re.search(r"\sZ", out), out)

    m.send(b"exit\n")
    m.expect(b"shell termine sur Console, relance")
    m.expect(PROMPT)
    check("shell relancé après exit", m.sh("echo $$").strip() != pid)
    m.send(b"kill -9 $$\n")
    m.expect(b"shell termine sur Console, relance")
    m.expect(PROMPT)
    check("shell relancé après kill -9", True)

    screen(m)
    usb(m)

    m.press("power", hold=2500)
    m.expect(b"init: appui long sur Power")
    m.finish(b"reboot: Power down")
    check("un appui long sur Power éteint la machine", "Kernel panic" not in m.log.decode(errors="replace"))


def without_devtmpfs():
    print("--- sans devtmpfs, comme sur certains noyaux Android", flush=True)
    m = Machine("rustine.nodevtmpfs")
    common(m)
    out = m.sh("mount")
    check("/dev est un tmpfs rempli par l'init", "tmpfs on /dev type tmpfs" in out and "devtmpfs on" not in out, out)
    usb(m)
    m.swipe(0, (360, 200), (360, 300))
    m.expect(b"init: premier toucher")
    check("le tactile marche sans devtmpfs", True)
    m.send(b"reboot\n")
    m.finish(b"reboot: Restarting system")
    check("reboot redémarre la machine", "Kernel panic" not in m.log.decode(errors="replace"))


def storage():
    print("--- stockage et batterie", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        disk = os.path.join(folder, "data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        m = Machine(disk=disk)
        m.expect(b"init: stockage : vda dans /data")
        m.send(b"\n")  # l'invite a pu s'afficher avant ce message
        m.expect(PROMPT)
        m.sh("echo bonjour > /data/essai")
        # Le service dure, ou meurt tout de suite si /tmp/vite existe.
        m.sh("mkdir /data/services; echo 'echo debut; [ -f /tmp/vite ] || exec sleep 1000' > /data/services/test")
        m.send(b"chmod +x /data/services/test\n")
        m.expect(b"init: service test lance")
        out = m.sh("sleep 1; ps")
        check("service lancé dès que son fichier est exécutable", "sleep 1000" in out, out)
        m.send(b"touch /tmp/vite; killall sleep\n")
        m.expect(b"init: service test termine")
        m.expect(b"init: service test lance")
        m.expect(b"relance dans 2 s")
        m.send(b"rm /tmp/vite\n")
        m.expect(b"init: service test lance")
        check("service lancé, puis relancé de moins en moins vite", True)
        out = m.sh("sleep 1; cat /data/services-sortie/test.txt")
        check("sortie du service gardée", "debut" in out, out)
        m.send(b"echo 3350000 > /sys/module/test_power/parameters/battery_voltage\n")
        m.expect(b"init: batterie vide, arret")
        m.finish(b"reboot: Power down")
        check("batterie vide : arrêt automatique", True)
        state = subprocess.run(["e2fsck", "-fn", disk], capture_output=True, text=True)
        check("/data démonté proprement", state.returncode == 0 and "recovering" not in state.stdout,
              state.stdout + state.stderr)

        m = Machine(disk=disk)
        m.expect(b"init: stockage : vda dans /data")
        m.send(b"\n")  # l'invite a pu s'afficher avant ce message
        m.expect(PROMPT)
        time.sleep(2)
        out = m.sh("cat /data/essai /data/journal.txt")
        check("fichiers et journal gardés entre deux démarrages", "bonjour" in out
              and out.count("--- demarrage ---") == 2 and "batterie vide, arret" in out, out)
        out = m.sh("sleep 3; ps")
        check("service lancé au démarrage suivant", "sleep 1000" in out, out)
        m.send(b"rm /data/services/test\n")
        m.expect(b"init: service test arrete")
        out = m.sh("sleep 1; ps")
        check("service supprimé : ses programmes s'arrêtent", "sleep 1000" not in out, out)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


SCENARIOS = {"devtmpfs": with_devtmpfs, "nodevtmpfs": without_devtmpfs, "stockage": storage}
for name in sys.argv[1:] or SCENARIOS:
    SCENARIOS[name]()
