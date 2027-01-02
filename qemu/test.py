#!/usr/bin/env python3
"""Démarre le mini-OS dans QEMU et vérifie son comportement par la console série."""
import glob, gzip, hashlib, http.client, json, os, re, selectors, socket, struct, subprocess, sys, tempfile, time, unicodedata, zipfile

from puce import Chip

HERE = os.path.dirname(os.path.abspath(__file__))
RUN = os.path.join(HERE, "run.sh")
PROMPT = b"/ # "


class Machine:
    def __init__(self, *options, disk="", port="", chip=""):
        self.dir = tempfile.TemporaryDirectory()
        self.qmp = os.path.join(self.dir.name, "qmp")
        self.proc = subprocess.Popen([RUN, *options], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.STDOUT, env={**os.environ, "RUSTINE_QMP": self.qmp, "RUSTINE_DISQUE": disk, "RUSTINE_PORT": port, "RUSTINE_PUCE": chip,
                                                                    "RUSTINE_HEURE": "2027-01-01T21:00:00"})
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

    def swipe(self, finger, *points, hold=0):
        """Pose un doigt, le fait glisser par chaque point (en pixels), attend, puis le lève."""
        def frame(kind, x=0, y=0):
            touch = lambda kind, **more: {"type": "mtt", "data": {
                "type": kind, "slot": finger, "tracking-id": -1 if kind == "end" else finger, "axis": "x", "value": 0, **more}}
            events = [touch(kind)] if kind != "update" else []
            if kind != "end":
                events += [touch("data", axis="x", value=x * 32768 // 720),
                           touch("data", axis="y", value=y * 32768 // 1560)]
            return "input-send-event", {"events": events}
        self.control(*(frame("update" if i else "begin", *p) for i, p in enumerate(points)))
        time.sleep(hold)
        self.control(frame("end"))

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


def shell_pid(m):
    """Numéro du shell. Un message du noyau peut se glisser autour de la réponse."""
    return re.search(r"^(\d+)\r?$", m.sh("echo $$"), re.M)[1]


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


def unit(x, y):
    """Convertit des unités logiques de l'interface en pixels."""
    return round(x * 2), round(y * 2)


def pause(seconds):
    """Laisse le temps à l'écran de suivre. `RUSTINE_LENTEUR=3` triple les attentes, pour un ordinateur chargé."""
    time.sleep(seconds * float(os.environ.get("RUSTINE_LENTEUR", "1")))


# La barre de l'accueil et de la liste des applis.
SEARCH = (180, 734)
BACK = (28, 60)
# Un téléphone déjà pris en main : ni bienvenue, ni conseil, ni nouvelle version à présenter.
SETTINGS = "veille jamais\nconseil vu\nbienvenue vu\nversion 99\n"


def tap(m, x, y):
    m.swipe(0, unit(x, y))


def unlock(m):
    m.swipe(0, unit(180, 660), unit(180, 560), unit(180, 460))
    pause(1)


def open_app(m, name):
    """Depuis l'accueil, cherche une appli ou un réglage par ses premières lettres, et ouvre le premier résultat."""
    tap(m, *SEARCH)
    m.expect(b"interface: ouvre Applis")
    pause(0.5)
    tap(m, *SEARCH)
    pause(0.5)
    plain = unicodedata.normalize("NFD", name.lower()).encode("ascii", "ignore").decode()
    type_text(m, plain[:4] + "\n")
    m.expect(f"interface: ouvre {name}".encode())


def type_text(m, text):
    """Tape des lettres, des espaces et Entrée sur le clavier de l'écran."""
    for c in text:
        for row, keys in enumerate(("azertyuiop", "qsdfghjklm", "wxcvbn")):
            if c in keys:
                x = (72 + 36 * keys.index(c)) if row == 2 else (19.8 + 35.6 * keys.index(c))
                tap(m, x, 592 + 52 * row)
        if c in " \n":
            tap(m, {" ": 170, "\n": 322}[c], 748)
        pause(0.05)


def screen(m):
    pause(3)  # le logo cède la place à l'accueil
    color = m.screenshot()
    seen = color(*unit(42, 518)), color(*unit(5, 480))
    check("accueil : les applis sont affichées", seen == ("ffd23f", "14171a"), seen + (m.tail(),))

    open_app(m, "Dessin")
    m.swipe(0, unit(50, 200), unit(300, 200))
    m.swipe(1, unit(50, 400), unit(300, 450))
    pause(1)
    color = m.screenshot()
    seen = color(*unit(175, 200)), color(*unit(175, 425)), color(*unit(175, 250))
    check("chaque doigt laisse un trait continu", seen == ("ff6b2c", "ff6b2c", "14171a"), seen)

    m.press("power")
    m.expect(b"interface: ecran eteint")
    m.press("power")
    m.expect(b"interface: ecran rallume")
    pause(1)
    check("l'écran se rallume verrouillé", m.screenshot()(*unit(180, 660)) == "ff6b2c")
    unlock(m)
    check("Power éteint puis rallume l'écran, sans rien perdre", m.screenshot()(*unit(175, 200)) == "ff6b2c")
    m.press("volumeup")
    m.expect(b"interface: volume 7")
    check("le bouton règle le volume", True)
    tap(m, *BACK)
    m.expect(b"interface: accueil")

    open_app(m, "Terminal")
    pause(1)
    type_text(m, "touch essai\n")
    pause(1)
    m.send(b"\n")
    m.expect(PROMPT)
    out = m.sh("ls -l /essai; ps -o pid,ppid,tty,comm | grep sh")
    check("une commande tapée au clavier tactile s'exécute", out.startswith("-rw"), out)
    tap(m, *BACK)
    m.expect(b"interface: accueil")
    pause(1)
    m.swipe(0, unit(180, 620), unit(180, 500), unit(180, 300))
    m.expect(b"interface: ouvre Applis")
    pause(1)
    check("glisser vers le haut montre toutes les applis, et le terminal ouvert a sa pastille", m.screenshot()(*unit(245, 366)) == "ff6b2c")
    tap(m, *BACK)
    m.expect(b"interface: accueil")
    pause(1)
    open_app(m, "Terminal")
    type_text(m, "exit\n")
    m.expect(b"interface: accueil")
    check("exit ramène à l'accueil", True)
    open_app(m, "Journal")
    pause(1)
    m.screenshot()
    tap(m, *BACK)
    m.expect(b"interface: accueil")

    m.send(b"killall interface\n")
    m.expect(b"init: interface termine, relance")
    m.expect(b"interface: ecran :")
    pause(2)
    check("l'interface plantée revient, sans gêner l'init", m.screenshot()(*unit(42, 518)) == "ffd23f")
    m.send(b"\n")
    m.expect(PROMPT)


def with_devtmpfs():
    m = Machine()
    common(m)
    check("le shell a un terminal de contrôle", "can't access tty" not in m.log.decode(errors="replace"))
    pid = shell_pid(m)

    m.send(b"sleep 1000\n")
    pause(1)
    m.send(b"\x03")
    m.expect(PROMPT)
    check("Ctrl+C arrête la commande, pas le shell", shell_pid(m) == pid)

    # Chaque sous-shell meurt avant son "sleep", qui devient orphelin.
    m.sh("for i in 1 2 3 4 5; do (sleep 1 &) ; done; sleep 3")
    out = m.sh("ps -o pid,ppid,stat,comm")
    check("orphelins récupérés, aucun zombie", "sleep" not in out and not re.search(r"\sZ", out), out)

    m.send(b"exit\n")
    m.expect(b"shell termine sur Console, relance")
    m.expect(PROMPT)
    check("shell relancé après exit", shell_pid(m) != pid)
    m.send(b"kill -9 $$\n")
    m.expect(b"shell termine sur Console, relance")
    m.expect(PROMPT)
    check("shell relancé après kill -9", True)

    out = m.sh("son")
    check("la carte son simulée est décrite", "Dummy" in out and re.search(r"Master Volume = -?\d+", out), out)
    out = m.sh("son essai; echo code $?")
    check("un essai passe par chaque chemin du son", "Essai 4" in out and "code 0" in out and "error" not in out, out)
    screen(m)
    m.expect(b"interface: mise en veille", timeout=90)
    check("l'écran s'éteint tout seul après une minute", True)
    usb(m)

    m.press("power", hold=2000)
    m.expect(b"interface: appui long sur Power")
    pause(1)
    tap(m, 180, 680)  # « Éteindre »
    m.expect(b"interface: arret demande : PowerOff")
    m.finish(b"reboot: Power down")
    check("un appui long sur Power propose d'éteindre, puis éteint", "Kernel panic" not in m.log.decode(errors="replace"))


def without_devtmpfs():
    print("--- sans devtmpfs, comme sur certains noyaux Android", flush=True)
    m = Machine("rustine.nodevtmpfs")
    common(m)
    out = m.sh("mount")
    check("/dev est un tmpfs rempli par l'init", "tmpfs on /dev type tmpfs" in out and "devtmpfs on" not in out, out)
    usb(m)
    open_app(m, "Réglages")
    check("le tactile marche sans devtmpfs", True)
    pause(1)
    tap(m, 320, 640)  # la croix du conseil
    pause(0.5)
    tap(m, 95, 688)  # « Rustine 21 »
    pause(1)
    tap(m, 180, 400)  # « Installer par câble »
    pause(1)
    tap(m, 265, 740)
    m.expect(b"interface: arret demande : Fastboot")
    m.finish(b"reboot: Restarting system with command 'bootloader'")
    check("les réglages redémarrent vers fastboot", "Kernel panic" not in m.log.decode(errors="replace"))


def set_magic(disk, magic):
    """Cache ou rétablit la signature ext4 du disque."""
    with open(disk, "r+b") as image:
        image.seek(1024 + 0x38)
        image.write(magic)


def storage():
    print("--- stockage et batterie", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        disk = os.path.join(folder, "data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        os.truncate(disk, 23 << 29)  # 11,5 Gio, comme userdata sur le Wiko
        # Un dossier prend la place du journal, pour le faire échouer.
        subprocess.run(["debugfs", "-w", "-R", "mkdir journal.txt", disk], check=True, capture_output=True)
        set_magic(disk, b"\0\0")
        m = Machine(disk=disk)
        m.expect(b"init: stockage : aucune partition RUSTINE")
        m.send(b"\n")
        m.expect(PROMPT)
        m.send(b"printf '\\123\\357' | dd of=/dev/vda bs=1 seek=1080 conv=notrunc\n")
        m.expect(b"init: stockage : vda dans /data")
        check("une partition tardive est ouverte", True)
        m.expect(b"init: stockage agrandi a toute la partition")
        m.expect(b"init: journal : Is a directory")
        m.send(b"\n")  # l'invite a pu s'afficher avant ce message
        m.expect(PROMPT)
        out = m.sh("df -m /data")
        check("/data occupe toute la partition", int(out.split("/data")[0].split()[-4]) > 11300, out)
        m.sh("rm -r /data/journal.txt")  # il est rouvert un peu plus tard, voir la suite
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
        pause(2)
        out = m.sh("cat /data/essai /data/journal.txt")
        check("fichiers et journal gardés entre deux démarrages", "bonjour" in out
              and out.count("--- demarrage ---") == 2 and "batterie vide, arret" in out, out)
        out = m.sh("sleep 3; ps")
        check("service lancé au démarrage suivant", "sleep 1000" in out, out)
        m.send(b"rm /data/services/test\n")
        m.expect(b"init: service test arrete")
        out = m.sh("sleep 1; ps")
        check("service supprimé : ses programmes s'arrêtent", "sleep 1000" not in out, out)
        m.sh("echo 'trap : TERM; while :; do sleep 1; done' > /data/services/sourd")
        m.send(b"chmod +x /data/services/sourd\n")
        m.expect(b"init: service sourd lance")
        pause(1)
        m.send(b"rm /data/services/sourd\n")
        m.expect(b"init: service sourd force a s'arreter")
        out = m.sh("sleep 2; ps")
        check("un service qui ignore la demande est arrêté de force", "services/sourd" not in out, out)
        m.send(b"reboot\n")
        m.finish(b"reboot: Restarting system")
        check("reboot redémarre la machine", True)
        # Le journal, affiché plus haut, garde le message du premier démarrage, sans « init: ».
        check("/data n'est agrandi qu'une fois", "init: stockage agrandi" not in m.log.decode(errors="replace"))


def user_of(m, program):
    """Utilisateur d'un programme qui tourne, ou None."""
    found = re.search(rf"^\s*(\d+)\s+{re.escape(program)}", m.sh("ps -o user,args"), re.M)
    return found and int(found[1])


def shows(m, at, wanted, seconds=8):
    """Attend qu'un point de l'écran prenne la couleur voulue."""
    limit = time.monotonic() + seconds
    while m.screenshot()(*at) != wanted:
        if time.monotonic() > limit:
            return False
        time.sleep(0.3)
    return True


def said(m, command):
    """Comme `sh`, sans un message du noyau arrivé pendant qu'on tapait."""
    return m.sh(command).split("F''IN")[-1].strip()


def status_of(m, program):
    """Groupes et filtre d'un programme qui tourne, d'après le noyau."""
    found = re.search(rf"^\s*(\d+)\s+{re.escape(program)}", m.sh("ps -o pid,args"), re.M)
    out = m.sh(f"cat /proc/{found[1]}/status") if found else ""
    fields = dict(re.findall(r"^(\w+):[ \t]*([^\r\n]*?)\s*$", out, re.M))
    return fields.get("Groups"), fields.get("Seccomp")


def apps():
    print("--- applis", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        disk, package = os.path.join(folder, "data.img"), os.path.join(folder, "snake.rustine")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "snake", package], check=True)
        # Le même programme, sous un autre nom : une appli ajoutée par l'utilisateur.
        with open(package, "rb") as archive:
            added = archive.read().replace(b'id = "snake"\nnom = "Snake"', b'id = "essai"\nnom = "Essai"', 1)
        weather = os.path.join(folder, "meteo")
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "meteo", weather], check=True)
        for name, data in (("essai", added), ("casse", added[:5000])):
            with open(os.path.join(folder, name), "wb") as archive:
                archive.write(data)
        with open(os.path.join(folder, "reglages"), "w") as file:
            file.write("veille jamais\n")
        commands = ["mkdir applis", f"write {folder}/reglages reglages", *(f"write {folder}/{name} applis/{name}.rustine" for name in ("essai", "casse", "meteo"))]
        for command in commands:
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)

        # L'accueil : Météo, Bloc-notes, Horloge, puis Réveil et Réglages. Essai n'est que dans la liste.
        timer, dot = (294, 518), unit(324, 488)
        m = Machine(disk=disk)
        # L'ordre des installations est celui du dossier.
        for start, name in [(m.pos, name) for name in (b"essai", b"meteo")]:
            m.pos = start
            m.expect(b"interface: appli " + name + b" installee")
        check("un paquet posé dans /data/applis est installé", True)
        pause(2)
        m.send(b"\n")
        m.expect(PROMPT)
        out = m.sh("ls /data/applis")
        check("un paquet abîmé est mis de côté", out.split() == ["casse.refuse", "essai", "meteo"], out)
        pause(3)
        check("le premier démarrage souhaite la bienvenue", m.screenshot()(*unit(40, 740)) == "ff6b2c")
        tap(m, 180, 370)  # « Écran »
        m.expect("interface: ouvre Réglages".encode())
        pause(1)
        m.swipe(0, unit(4, 300), unit(50, 300), unit(100, 300))
        m.expect(b"interface: accueil")
        check("glisser depuis le bord gauche ramène en arrière", True)
        pause(1)
        tap(m, 180, 740)  # « Commencer »
        pause(1)
        open_app(m, "Essai")
        pause(1)
        check("l'appli ajoutée s'ouvre", user_of(m, "/data/applis/essai/appli"), m.sh("ps -o user,args"))
        tap(m, *BACK)
        m.expect(b"interface: accueil")

        open_app(m, "Horloge")
        pause(1)
        user = user_of(m, "/applis/horloge/appli")
        check("chaque appli a son utilisateur, jamais root", user and user >= 10000
              and user != user_of(m, "/data/applis/essai/appli"), user)
        tap(m, 180, 750)  # « Minuteur »
        pause(1)
        tap(m, 180, 676)  # « Démarrer »
        pause(1)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        pause(1)
        check("le minuteur continue, avec une pastille sur l'accueil", m.screenshot()(*dot) == "ff6b2c")

        open_app(m, "Bloc-notes")
        pause(1)
        tap(m, 180, 740)  # « Nouvelle note »
        pause(1)
        type_text(m, "bonjour a tous")
        pause(1)
        m.screenshot()
        tap(m, *BACK)  # la note
        pause(1)
        tap(m, *BACK)  # la liste
        m.expect(b"interface: accueil")
        out = m.sh("cd /data/donnees; ls -ld bloc-notes; cat bloc-notes/note-1; cd /")
        check("une note tapée est gardée dans un dossier privé", "drwx------" in out
              and "bonjour a tous" in out.lower(), out)

        open_app(m, "Météo")
        pause(1)
        seen = status_of(m, "/data/applis/meteo/appli")
        check("sans accord, le noyau coupe internet à l'appli", seen == ("", "2"), seen)
        check("et la question arrive", shows(m, (300, 1097), "87929a", 20))
        pause(1)
        tap(m, 90, 740)  # « Refuser »
        m.expect(b"interface: internet pour meteo : non")
        pause(1)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        open_app(m, "Réglages")
        pause(1)
        tap(m, 265, 524)  # « Accès »
        pause(1)
        tap(m, 180, 156)  # l'interrupteur de Météo
        m.expect(b"interface: internet pour meteo : oui")
        tap(m, *BACK)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        open_app(m, "Météo")
        pause(1)
        seen = status_of(m, "/data/applis/meteo/appli"), m.sh("cat /data/autorisations").strip()
        check("l'accord donné dans les réglages rend internet à l'appli", seen == (("3003", "0"), "meteo oui Météo"), seen)
        tap(m, *BACK)
        m.expect(b"interface: accueil")

        open_app(m, "Snake")
        pause(1)
        tap(m, 180, 740)  # « Jouer »
        pause(1)
        m.send(b"killall -9 appli\n")
        m.expect(b"interface: snake terminee")
        check("un plantage est expliqué, et l'appli peut être relancée", shows(m, unit(200, 740), "ff6b2c"))
        tap(m, 265, 740)
        m.expect(b"interface: ouvre Snake")
        pause(1)
        m.screenshot()
        # Snake seulement : l'horloge travaille encore en arrière-plan.
        m.send(b"kill -STOP $(ps -o pid,args | awk '$2 ~ /snake/ {print $1}')\n")
        pause(1)
        tap(m, *BACK)
        m.expect(b"interface: snake ne repond plus")
        check("une appli bloquée est arrêtée", True)
        check("le minuteur planté en arrière-plan repart", shows(m, dot, "ff6b2c"))
        pause(2)
        m.swipe(0, unit(60, 10), unit(60, 100), unit(60, 200))
        pause(1)
        check("le volet s'ouvre depuis la barre d'état", m.screenshot()(*unit(300, 60)) != "14171a")
        tap(m, 300, 392)  # « Tout retirer »
        pause(1)
        tap(m, 265, 392)  # « Accueil »
        m.expect(b"interface: accueil")
        pause(1)
        m.swipe(0, unit(*timer), hold=0.8)
        pause(1)
        m.screenshot()
        tap(m, 180, 560)  # « Fermer l'appli »
        pause(1)
        check("fermer le minuteur demande confirmation", m.screenshot()(*unit(265, 717)) == "ffa3b1")
        tap(m, 265, 740)
        m.expect(b"interface: horloge fermee")
        pause(1)
        check("l'appui long permet de fermer l'appli", m.screenshot()(*dot) != "ff6b2c")
        m.swipe(0, unit(*timer), hold=0.8)
        pause(1)
        tap(m, 180, 620)  # « Ranger l'accueil »
        m.expect(b"interface: ouvre Applis")
        pause(1)
        m.swipe(0, unit(294, 310), unit(180, 320), unit(66, 310))
        pause(1)
        tap(m, 330, 60)  # « Fini »
        m.expect(b"interface: accueil")
        pause(1)
        order = said(m, "cat /data/accueil")
        check("une appli glissée change de place", "0 horloge" in order and "2 meteo" in order and "vue essai" in order, order)
        # Deux applis quittées de nuit : un programme à part, et un écran de l'interface.
        open_app(m, "Bloc-notes")
        pause(1)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        pause(1)
        open_app(m, "Réglages")
        tap(m, 90, 364)  # « Écran »
        pause(1)
        tap(m, 293, 258)  # « Jour »
        pause(1)
        tap(m, *BACK)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        pause(1)
        m.swipe(0, unit(180, 776), unit(180, 650), unit(180, 500))
        pause(1)
        check("les applis ouvertes sont là", shows(m, unit(300, 760), "e9eef0"))
        color = m.screenshot()
        # Le fond de la seconde image, puis son bord, qui prouve qu'elle est affichée.
        seen = color(*unit(200, 290)), color(*unit(260, 312)) != "e9eef0"
        check("les images des applis ouvertes suivent le thème", seen == ("e9eef0", True), seen)
        tap(m, 180, 740)  # « Accueil »
        pause(1)
        m.press("volumeup")
        m.expect(b"interface: volume 7")
        status = "ls -l /proc/$(pidof interface)/fd"
        out = m.sh(status)
        check("changer le volume fait entendre une note", "pcmC0D0p" in out, out)
        pause(3)
        out = m.sh(status)
        check("le haut-parleur s'éteint ensuite", "pcmC0D0p" not in out and "interface: son" not in m.tail(), out)
        open_app(m, "Bloc-notes")
        pause(1)
        seen = m.screenshot()(*unit(5, 5)), m.screenshot()(*unit(5, 400))
        check("les couleurs de jour valent aussi pour les applis", seen == ("e9eef0", "e9eef0"), seen)
        m.send(b"killall interface\n")
        m.expect(b"interface: ecran :")
        pause(3)
        m.send(b"\n")
        m.expect(PROMPT)
        out = m.sh("cat /data/reglages")
        check("l'affichage choisi est gardé", m.screenshot()(*unit(5, 480)) == "e9eef0", out)

        check("l'accueil rangé est gardé", said(m, "cat /data/accueil") == order)

        def added():
            """La couleur de la place d'Essai dans la liste, après Snake et Dessin."""
            tap(m, *SEARCH)
            m.expect(b"interface: ouvre Applis")
            pause(1)
            color = m.screenshot()(*unit(203, 358))
            tap(m, *BACK)
            m.expect(b"interface: accueil")
            pause(1)
            return color

        check("l'appli ajoutée est dans la liste", added() != "e9eef0")
        m.send(b"rm -r /data/applis/essai\n")
        m.expect(PROMPT)
        pause(4)
        check("une appli retirée quitte la liste", added() == "e9eef0")
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")
        check("arrêt propre", "Kernel panic" not in m.log.decode(errors="replace"))


def image_of(number, broken=False):
    """L'image de Rustine sous un autre numéro, et sans interface si `broken`."""
    with gzip.open(os.path.join(HERE, "out", "initramfs.gz")) as file:
        archive = file.read()
    with open(os.path.join(HERE, "..", "VERSION"), "rb") as file:
        base = file.read()
    # Les tailles ne changent pas : rien d'autre à corriger dans l'archive.
    other = b"%*d\n" % (len(base) - 1, number)
    changed = re.sub(rb"(etc/version\0+)" + re.escape(base), lambda found: found[1] + other, archive)
    assert changed != archive
    if broken:
        changed = changed.replace(b"sbin/interface\0", b"sbin/interfacX\0")
    return gzip.compress(changed, 1)


def versions():
    """Les versions rangées dans /data : bonne, en panne, puis abîmée."""
    print("--- versions", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        disk = os.path.join(folder, "data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        images = {number: image_of(number, number == 92) for number in (91, 92, 93)}
        sums = {number: hashlib.sha256(image).hexdigest() for number, image in images.items()}
        images[93] = images[93][:-1000] + bytes(1000)
        commands = ["mkdir rustine"]
        for number, image in images.items():
            with open(os.path.join(folder, str(number)), "wb") as file:
                file.write(image)
            # Ailleurs pour les suivantes : Rustine efface une image qui ne sert pas.
            commands.append(f"write {folder}/{number} " + ("rustine/91.gz" if number == 91 else f"{number}.gz"))
        with open(os.path.join(folder, "etat"), "w") as file:
            file.write(f"actuelle 91 {sums[91]}\nessai\n")
        commands.append(f"write {folder}/etat rustine/etat")
        for command in commands:
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)

        def start(number):
            m = Machine(disk=disk)
            m.expect(b"init: passage a la version %d" % number)
            m.expect(b"init: version %d, rangee dans /data" % number)
            m.expect(b"init: stockage : vda dans /data")
            m.send(b"\n")
            m.expect(PROMPT)
            return m

        def stage(m, number):
            m.sh(f"cp /data/{number}.gz /data/rustine/")
            said(m, f"printf 'actuelle {number} {sums[number]}\\navant 91 {sums[91]}\\nessai\\n' > /data/rustine/etat; sync")
            m.send(b"reboot\n")
            m.finish(b"reboot: Restarting system")

        m = start(91)
        out = m.sh("cat /etc/version; ls -l /proc/1/exe; ls /; mount | grep -c ' on / '")
        check("la version de /data remplace celle de la partition", "91" in out and "-> /init" in out and "nouvelle" not in out, out)
        out = m.sh("free -m | grep Mem; df -m /")
        check("l'ancienne racine a rendu sa mémoire", int(re.search(r"Mem:\s+\d+\s+(\d+)", out)[1]) < 120, out)
        m.expect(b"interface: version 91 confirmee")
        m.send(b"\n")
        m.expect(PROMPT)
        out = said(m, "cat /data/rustine/etat")
        check("elle fait ses preuves", "essai" not in out and "demarrages 0" in out, out)
        stage(m, 92)

        m = start(92)
        m.expect(b"init: version jamais confirmee", 200)
        m.finish(b"reboot: Restarting system")
        check("une version en panne redémarre seule", True)

        m = start(91)
        out = said(m, "cat /data/rustine/etat")
        check("la version d'avant revient, et sait pourquoi", "echec 92" in out and "actuelle 91" in out, out)
        out = said(m, "cat /data/journal.txt")
        check("le journal garde le choix de la version", "passage a la version" in out or "version 92" in out, out)
        stage(m, 93)

        m = Machine(disk=disk)
        m.expect(b"init: version 93 ecartee : image abimee")
        m.expect(b"init: version 91, rangee dans /data")
        check("une image abîmée n'est jamais lancée", True)
        m.expect(b"interface: version 91 confirmee")
        m.send(b"\n")
        m.expect(PROMPT)
        m.sh("echo abime > /data/rustine/91.gz; sync")
        m.send(b"reboot\n")
        m.finish(b"reboot: Restarting system")

        m = Machine(disk=disk)
        m.expect(b"init: version 91 ecartee")
        m.expect(b"interface: entree event0")
        m.send(b"\n")
        m.expect(PROMPT)
        out = said(m, "cat /etc/version")
        check("sans version valable, celle de la partition démarre", "9" not in out and out.strip().isdigit(), out)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")
        state = subprocess.run(["e2fsck", "-fn", disk], capture_output=True, text=True)
        check("/data reste propre", state.returncode == 0, state.stdout + state.stderr)


def update():
    """Une mise à jour de bout en bout : annonce, pannes, installation, retour, version qui ne démarre pas."""
    print("--- mise-a-jour", flush=True)
    sys.path.insert(0, os.path.join(HERE, "..", "systeme"))
    from publier import announce

    with open(os.path.join(HERE, "..", "VERSION")) as file:
        base = int(file.read())
    target = "armv7-unknown-linux-musleabihf"
    with tempfile.TemporaryDirectory() as folder:
        # Un dossier à part : les images ne doivent jamais contenir cette variante.
        build = os.path.join(HERE, "..", "target", "essai")
        subprocess.run(["cargo", "build", "--quiet", "--release", "--target", target, "-p", "mise-a-jour", "--features", "essai",
                        "--target-dir", build], cwd=os.path.join(HERE, ".."), check=True)
        disk = os.path.join(folder, "data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        good, broken = image_of(91), image_of(92, broken=True)
        files = {"reglages": SETTINGS.replace("version 99", f"version {base}").encode(),
                 "essai/derniere.txt": announce(good)[1].encode(), "essai/derniere-92.txt": announce(broken)[1].encode(),
                 "essai/rustine-91.gz": good[:-1000] + bytes(1000), "essai/bonne.gz": good, "essai/rustine-92.gz": broken,
                 "essai/coupure": b"2000000\n"}
        with open(os.path.join(build, target, "release", "mise-a-jour"), "rb") as file:
            files["essai/mise-a-jour"] = file.read()
        commands = ["mkdir essai"]
        for number, (name, data) in enumerate(files.items()):
            with open(os.path.join(folder, str(number)), "wb") as file:
                file.write(data)
            commands.append(f"write {folder}/{number} {name}")
        for command in commands:
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)

        def start(number=None):
            m = Machine(disk=disk)
            if number:
                m.expect(b"init: passage a la version %d" % number)
            m.expect(b"interface: entree event0")
            m.send(b"\n")
            m.expect(PROMPT)
            pause(3)
            return m

        def connect(m):
            """Le téléchargement lit /data/essai, et le Wi-Fi se dit connecté."""
            m.sh("cat /data/essai/mise-a-jour > /sbin/mise-a-jour; chmod 755 /sbin/mise-a-jour")
            m.sh("mkdir -p /run/wifi; printf 'etape\\tconnecte\\n' > /run/wifi/etat")

        def open_page(m):
            open_app(m, "Réglages")
            pause(1)
            tap(m, 95, 688)  # « Rustine 21 »
            pause(1)

        poster = unit(40, 200)
        # Le jaune de la 91, le bleu de la 21 et la couleur crème de la 92.
        yellow, cream = "ffd23f", "f3e8d2"
        main = unit(40, 740)

        m = start()
        connect(m)
        m.expect(b"interface: mise a jour : version 91 en ligne")
        pause(2)
        check("la nouvelle version s'annonce par un bandeau", m.screenshot()(*unit(30, 80)) == "1e2327")
        tap(m, 180, 128)  # « Voir »
        m.expect("interface: ouvre Réglages".encode())
        pause(1)
        check("le bandeau mène à l'écran de la version", shows(m, poster, yellow) and shows(m, main, "ff6b2c"))
        tap(m, 180, 740)  # « Télécharger »
        pause(2)
        out = m.sh("cat /proc/$(pidof mise-a-jour)/status")
        check("celui qui télécharge n'a aucun droit", re.search(r"Uid:\s+9000\s+9000\s+9000\s+9000", out)
              and re.search(r"Groups:\s+3003\s*$", out, re.M) and re.search(r"NoNewPrivs:\s+1", out), out)
        m.expect(b"interface: mise a jour : Cut")
        check("une coupure se dit sur place", shows(m, main, "ff6b2c"))
        out = said(m, "ls /data/rustine; cat /data/rustine/etat; rm /data/essai/coupure")
        check("ce qui est reçu est gardé, et rien n'est installé", ".partiel" in out and "91.gz" not in out and "actuelle" not in out, out)
        tap(m, 180, 740)  # « Reprendre »
        m.expect(b"interface: mise a jour : Damaged")
        out = said(m, "ls /data/rustine; cat /data/essai/bonne.gz > /data/essai/rustine-91.gz; rm /data/essai/bonne.gz")
        check("une image abîmée n'est pas gardée", "91" not in out, out)
        pause(1)
        tap(m, 180, 740)  # « Télécharger à nouveau »
        m.expect(b"interface: mise a jour : image recue et verifiee")
        m.send(b"reboot\n")
        m.finish(b"reboot: Restarting system")

        m = start()
        check("une version prête ne s'installe pas seule", b"passage a la version" not in m.log, m.tail())
        open_page(m)
        check("elle attend dans les réglages", shows(m, poster, yellow))
        tap(m, 265, 740)  # « Installer »
        m.finish(b"reboot: Restarting system")

        m = start(91)
        check("la nouvelle version se présente", shows(m, unit(5, 600), yellow))
        m.expect(b"interface: version 91 confirmee")
        tap(m, 180, 740)  # « Continuer »
        check("puis l'accueil revient", shows(m, unit(5, 600), "14171a"))
        open_page(m)
        tap(m, 180, 410)  # « Revenir à Rustine 21 »
        pause(1)
        tap(m, 265, 740)  # « Revenir »
        m.finish(b"reboot: Restarting system")

        m = start()
        check("la version d'avant revient sur demande", b"passage a la version" not in m.log, m.tail())
        open_page(m)
        tap(m, 265, 740)  # « Installer », sans rien télécharger
        m.finish(b"reboot: Restarting system")

        m = start(91)
        connect(m)
        m.expect(b"interface: version 91 confirmee")
        check("une version déjà vue ne se présente plus", shows(m, unit(5, 600), "14171a"))
        m.send(b"\n")
        m.expect(PROMPT)
        m.sh("cat /data/essai/derniere-92.txt > /data/essai/derniere.txt")
        open_page(m)
        tap(m, 180, 740)  # « Chercher »
        m.expect(b"interface: mise a jour : version 92 en ligne")
        check("la recherche à la main trouve la suivante", shows(m, poster, cream))
        tap(m, 180, 740)  # « Télécharger »
        m.expect(b"interface: mise a jour : image recue et verifiee")
        pause(1)
        tap(m, 265, 740)  # « Installer »
        m.finish(b"reboot: Restarting system")

        m = Machine(disk=disk)
        m.expect(b"init: passage a la version 92")
        m.expect(b"init: version jamais confirmee", 200)
        m.finish(b"reboot: Restarting system")
        m = start(91)
        check("une version en panne laisse la place, et le téléphone le dit", True)
        pause(1)
        tap(m, 90, 740)  # « Journal »
        m.expect(b"interface: ouvre Journal")
        m.send(b"\n")
        m.expect(PROMPT)
        out = said(m, "cat /data/rustine/etat; ls /data/rustine")
        check("l'échec n'est dit qu'une fois, et l'image est effacée",
              "ecartee 92" in out and "echec" not in out and "92.gz" not in out, out)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


def patchwork():
    """Rapièce, telle qu'elle est publiée dans le magasin."""
    print("--- rapiece", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        disk, settings = os.path.join(folder, "data.img"), os.path.join(folder, "reglages")
        [package] = glob.glob(os.path.join(HERE, "..", "magasin", "rapiece-*.rustine"))
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        with open(settings, "w") as file:
            file.write(SETTINGS)
        for command in ("mkdir applis", f"write {settings} reglages", f"write {package} applis/rapiece.rustine"):
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)
        m = Machine(disk=disk)
        m.expect(b"interface: appli rapiece installee")
        pause(3)
        m.send(b"\n")
        m.expect(PROMPT)
        open_app(m, "Rapièce")
        pause(1)
        check("la règle est montrée avant de jouer", shows(m, unit(45, 220), "ffd23f") and shows(m, unit(40, 740), "ff6b2c"))
        tap(m, 180, 740)  # « Jouer »
        pause(0.5)
        check("les quatre boutons remplacent « Jouer »", shows(m, unit(40, 720), "14171a"))
        # Deux piles côte à côte : quel que soit le tirage, elles restent basses.
        for column in (0, 4, 0, 4):
            for _ in range(8):
                tap(m, 58, 732)  # à gauche toute
            for _ in range(column):
                tap(m, 302, 732)
            tap(m, 221, 732)  # poser
        # Une appli qui suit le doigt : un appui pour tourner, un glissement pour poser.
        tap(m, 180, 300)
        m.swipe(0, unit(180, 300), unit(182, 330), unit(184, 380))
        pause(0.5)
        m.screenshot()
        tap(m, 320, 60)  # « Pause »
        pause(1)
        check("la pause propose de reprendre", shows(m, unit(40, 740), "ff6b2c"))
        kept = said(m, "cat /data/donnees/rapiece/partie").split()
        check("la partie en pause est gardée", len(kept) == 21 and int(kept[1]) >= 25, kept)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        pause(1)
        open_app(m, "Rapièce")
        pause(1)
        check("la partie est encore là", shows(m, unit(40, 740), "ff6b2c"))
        tap(m, 180, 740)  # « Reprendre »
        for _ in range(20):
            tap(m, 221, 732)
        pause(1.5)
        check("la pile pleine finit sur un record", shows(m, unit(300, 110), "5cc8de"))
        kept = said(m, "ls /data/donnees/rapiece")
        check("il reste le record, plus la partie", kept == "record", kept)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


def lists():
    """Listes : une liste écrite au clavier, cochée jusqu'au bout, puis recommencée."""
    print("--- listes", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        here = lambda name: os.path.join(folder, name)
        disk = here("data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "listes", here("listes.rustine")], check=True)
        with open(here("reglages"), "w") as file:
            file.write(SETTINGS)
        for command in ("mkdir applis", f"write {here('reglages')} reglages", f"write {here('listes.rustine')} applis/listes.rustine"):
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)
        m = Machine(disk=disk)
        m.expect(b"interface: appli listes installee")
        pause(3)
        m.send(b"\n")
        m.expect(PROMPT)
        open_app(m, "Listes")
        pause(1)
        tap(m, 180, 740)  # « Nouvelle liste »
        pause(0.5)
        # Les positions du clavier sont celles des essais de l'appli, sous l'en-tête.
        letters = {"a": (20, 592), "z": (57, 592), "é": (20, 540)}
        for name in ("a", "z", "é"):
            tap(m, *letters[name])
            tap(m, 320, 748)  # « Entrée »
            pause(0.3)
        tap(m, *BACK)
        pause(1)
        check("la liste a ses deux lignes, et la pastille sur la première", shows(m, unit(28, 108), "ff6b2c"))
        tap(m, 150, 188)  # « Z »
        pause(1.5)
        check("la pastille avance", shows(m, unit(331, 108), "ff6b2c"))
        file = "cat /data/donnees/listes/listes.txt"
        kept = said(m, file).split()
        check("la ligne cochée est gardée", kept == ["#", "0", "A", "[x]", "Z", "[", "]", "É"], kept)
        tap(m, 150, 188)  # « É », maintenant en haut
        pause(1.5)
        tap(m, 260, 740)  # « Recommencer »
        pause(1.5)
        check("recommencer peut s'annuler", shows(m, unit(28, 108), "ff6b2c") and "x" not in said(m, file))
        tap(m, 300, 680)  # « Annuler »
        pause(1.5)
        check("tout est coché de nouveau", said(m, file).count("[x]") == 2)
        tap(m, *BACK)
        pause(0.5)
        check("la carte dit que tout est fait", shows(m, unit(150, 110), "ffd23f"))
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


def drums():
    """Rythme : le motif tourne sur une fausse carte son, on joue par-dessus, et tout s'arrête avec l'appli."""
    print("--- rythme", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        here = lambda name: os.path.join(folder, name)
        disk = here("data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "rythme", here("rythme.rustine")], check=True)
        with open(here("reglages"), "w") as file:
            file.write(SETTINGS)
        for command in ("mkdir applis", f"write {here('reglages')} reglages", f"write {here('rythme.rustine')} applis/rythme.rustine"):
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)
        m = Machine(disk=disk)
        m.expect(b"interface: appli rythme installee")
        pause(3)
        m.send(b"\n")
        m.expect(PROMPT)

        def beat(y):
            """La case sous la pastille, sur une image."""
            seen = m.screenshot()
            return next((step for step in range(8) if seen(*unit(34 + step * 41.7, y)) == "ff6b2c"), None)

        open_app(m, "Rythme")
        pause(1)
        check("le premier motif est posé, et rien ne joue", shows(m, unit(34, 180), "ffd23f") and beat(108) is None)
        tap(m, 270, 740)  # « Lancer »
        m.expect(b"interface: Rythme joue")
        pause(1.5)
        seen = set()
        for _ in range(6):
            pause(0.4)
            seen.add(beat(108))
        check("la pastille bat la mesure", len(seen) > 2 and None not in seen, seen)
        out = said(m, "ls -l /proc/[0-9]*/fd | grep snd")
        check("le son sort de la carte", "pcmC0D0p" in out, out)
        tap(m, 320, 60)  # « Jouer »
        pause(0.5)
        for _ in range(3):
            tap(m, 270, 400)  # « Clap »
        pause(0.5)
        tap(m, 270, 740)  # « Garder »
        pause(0.5)
        m.screenshot()
        tap(m, *BACK)
        pause(2.5)
        claps = said(m, "cat /data/donnees/rythme/motifs").split()[5]
        check("les frappes sont sur la grille", len(claps) == 8 and claps.count("x") > 1, claps)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        m.expect(b"interface: plus rien ne joue")
        pause(4)
        out = said(m, "ls -l /proc/[0-9]*/fd | grep snd")
        check("quitter l'appli éteint le haut-parleur", "pcmC0D0p" not in out, out)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


def mines():
    """Démineur : une petite partie commencée, quittée, reprise, puis gagnée en lisant où sont les mines."""
    print("--- demineur", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        here = lambda name: os.path.join(folder, name)
        disk = here("data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "demineur", here("demineur.rustine")], check=True)
        with open(here("reglages"), "w") as file:
            file.write(SETTINGS)
        for command in ("mkdir applis", f"write {here('reglages')} reglages", f"write {here('demineur.rustine')} applis/demineur.rustine"):
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)
        m = Machine(disk=disk)
        m.expect(b"interface: appli demineur installee")
        pause(3)
        m.send(b"\n")
        m.expect(PROMPT)

        def dig(index):
            """Une case du petit terrain, comptée depuis le haut à gauche."""
            tap(m, 47.5 + 53 * (index % 6), 168 + 53 * (index // 6))

        open_app(m, "Démineur")
        pause(1)
        check("le grand terrain attend, prêt à creuser", shows(m, unit(40, 160), "2a3036") and shows(m, unit(40, 740), "ff6b2c"))
        tap(m, 310, 60)  # « Plus petit »
        pause(0.5)
        dig(20)
        pause(1)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        pause(1)
        size, _, ground = said(m, "cat /data/donnees/demineur/partie").split()
        check("la partie quittée est gardée", size == "petit" and ground.count("m") == 6 and ground[20] == "o", ground)
        open_app(m, "Démineur")
        pause(1)
        for index in (index for index, letter in enumerate(ground) if letter == "."):
            dig(index)
        pause(2.5)
        check("le terrain propre finit sur une affiche, avec ses pastilles", shows(m, unit(300, 110), "eef2f4") and shows(m, unit(314, 354), "ff6b2c"))
        kept = said(m, "ls /data/donnees/demineur; cat /data/donnees/demineur/records").split()
        check("il reste le record, plus la partie", kept[:2] == ["records", "aucun"] and kept[2].isdigit(), kept)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


def radio():
    """Une fausse station, écoutée écran éteint sur une fausse carte son, puis mise en pause depuis l'écran verrouillé."""
    print("--- radio", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        here = lambda name: os.path.join(folder, name)
        disk = here("data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "radio", here("radio.rustine")], check=True,
                       env={**os.environ, "RUSTINE_FONCTIONS": "essai"})
        with open(here("reglages"), "w") as file:
            file.write(SETTINGS)
        with open(here("postes.json"), "w") as file:
            json.dump([{"name": name, "url_resolved": f"https://{name}.example", "codec": "MP3", "tags": "essai"}
                       for name in ("Jazz du port", "Onde bleue")], file)
        # Deux minutes de la, avec un titre tous les 8000 octets, comme une vraie radio.
        with open(os.path.join(HERE, "..", "applis", "radio", "samples", "la.mp3"), "rb") as file:
            tone = file.read() * 30
        title = "StreamTitle='Quartet de minuit - Quai 7';".encode().ljust(64, b"\0")
        with open(here("poste.mp3"), "wb") as file:
            for start in range(0, len(tone), 8000):
                piece = tone[start:start + 8000]
                file.write(piece + (b"\x04" + title if len(piece) == 8000 else b""))
        for command in ("mkdir applis", "mkdir essai", f"write {here('reglages')} reglages",
                        f"write {here('radio.rustine')} applis/radio.rustine", f"write {here('postes.json')} essai/postes.json",
                        f"write {here('poste.mp3')} essai/poste.mp3"):
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)
        m = Machine(disk=disk)
        m.expect(b"interface: appli radio installee")
        pause(3)
        m.send(b"\n")
        m.expect(PROMPT)

        def place():
            """Heure, et endroit du fichier où en est l'appli : elle n'avance qu'au rythme de la carte son."""
            out = said(m, "cat /proc/uptime; p=$(pidof appli); ls -l /proc/$p/fd | grep -q poste.mp3 && grep -h pos "
                          "$(ls -l /proc/$p/fd | grep poste.mp3 | sed \"s|.* \\([0-9]*\\) ->.*|/proc/$p/fdinfo/\\1|\")")
            read = re.search(r"pos:\s*(\d+)", out)
            return float(out.split()[0]), int(read[1]) if read else None

        def plays():
            """Vrai si la carte reçoit 8000 octets de MP3 par seconde, ni plus ni moins."""
            (start, first), _, (end, last) = place(), pause(6), place()
            if None in (first, last):
                return False, (first, last)
            speed = (last - first) / (end - start)
            return 7000 < speed < 9200, f"{speed:.0f} octets par seconde"

        open_app(m, "Radio")
        pause(2)
        tap(m, 265, 740)  # « Autoriser »
        m.expect(b"interface: internet pour radio : oui")
        pause(1)
        check("sans poste, elle propose d'en chercher", shows(m, unit(28, 110), "eef2f4") and shows(m, unit(40, 740), "ff6b2c"))
        tap(m, 180, 740)  # « Chercher un poste »
        pause(2)
        tap(m, 180, 198)  # le premier
        m.expect(b"interface: Radio joue")
        pause(4)
        m.screenshot()
        check("le son sort de la carte", *plays())
        def times():
            """Centièmes de seconde de processeur pris par l'interface et l'appli."""
            out = said(m, "cut -d' ' -f14,15 $(pidof interface appli | sed 's|[0-9]*|/proc/&/stat|g')")
            return sum(int(n) for line in re.findall(r"^\d+ \d+\s*$", out, re.M) for n in line.split())

        m.press("power")
        pause(2)
        before = times()
        good = plays()
        check("il continue écran éteint", *good)
        print(f"    processeur pendant ces secondes : {times() - before} centièmes")
        m.press("power")
        pause(1)
        seen = m.screenshot()
        button = next((y for y in range(210, 500) if seen(*unit(296, y)) == "2a3036"), None)
        check("l'écran verrouillé a un bouton pause", button, button)
        tap(m, 308, button + 4)
        m.expect(b"interface: plus rien ne joue")
        pause(1)
        check("en pause, la station est quittée", place()[1] is None)
        tap(m, 308, button + 4)
        m.expect(b"interface: Radio joue")
        unlock(m)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        pause(4)
        check("le même bouton la relance, et elle joue encore depuis l'accueil", *plays())
        kept = json.loads(said(m, "cat /data/donnees/radio/postes.json"))
        check("le poste est gardé", [s["name"] for s in kept["stations"]] == ["Jazz du port"], kept)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


def music():
    """Un fichier reçu devient un disque, avec sa pochette, et joue écran éteint."""
    print("--- musique", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        here = lambda name: os.path.join(folder, name)
        disk, samples = here("data.img"), os.path.join(HERE, "..", "applis")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "musique", here("musique.rustine")], check=True)
        with open(here("reglages"), "w") as file:
            file.write(SETTINGS)
        # Les étiquettes et la pochette du premier, puis deux minutes de la.
        with open(here("grues.mp3"), "wb") as file:
            for name, times in (("musique/samples/grues.mp3", 1), ("radio/samples/la.mp3", 30)):
                with open(os.path.join(samples, name), "rb") as sound:
                    file.write(sound.read() * times)
        for command in ("mkdir applis", "mkdir fichiers", "mkdir fichiers/recus", f"write {here('reglages')} reglages",
                        f"write {here('musique.rustine')} applis/musique.rustine",
                        f"write {here('grues.mp3')} fichiers/recus/grues.mp3",
                        *(f"write {samples}/musique/samples/{name} fichiers/recus/{name}" for name in ("train.flac", "ecume.m4a"))):
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)
        m = Machine(disk=disk)
        m.expect(b"interface: appli musique installee")
        pause(3)
        m.send(b"\n")
        m.expect(PROMPT)

        def place():
            """Heure, et endroit du fichier où en est l'appli."""
            out = said(m, "cat /proc/uptime; p=$(pidof appli); ls -l /proc/$p/fd | grep -q grues.mp3 && grep -h pos "
                          "$(ls -l /proc/$p/fd | grep grues.mp3 | sed \"s|.* \\([0-9]*\\) ->.*|/proc/$p/fdinfo/\\1|\")")
            read = re.search(r"pos:\s*(\d+)", out)
            return float(out.split()[0]), int(read[1]) if read else None

        def plays():
            (start, first), _, (end, last) = place(), pause(8), place()
            if None in (first, last):
                return False, (first, last)
            speed = (last - first) / (end - start)
            # La lecture avance par blocs de 32 Ko.
            return 3000 < speed < 14000, f"{speed:.0f} octets par seconde"

        open_app(m, "Musique")
        pause(2)
        m.screenshot()
        tap(m, 265, 740)  # « Autoriser »
        m.expect(b"interface: fichiers pour musique : oui")
        pause(1)  # elle redémarre
        groups, filtered = status_of(m, "/data/applis/musique/appli")
        check("elle lit les fichiers reçus, sans internet", groups == "9001" and filtered == "2", (groups, filtered))
        check("le premier disque est posé, avec son bouton", shows(m, unit(180, 575), "ff6b2c"))
        tap(m, 315, 60)  # « Disques »
        sleeve = lambda at: all(abs(a - b) < 8 for a, b in zip(bytes.fromhex(m.screenshot()(*at)), (0x0b, 0x64, 0x78)))
        pause(2)
        check("les deux disques sont là, dont un avec son image", sleeve(unit(200, 130)))
        tap(m, 265, 170)  # « Quai 7 »
        m.expect(b"interface: Musique joue")
        pause(6)  # le premier titre dure deux secondes
        check("le titre suivant commence, avec la même pochette", sleeve(unit(40, 130)))
        check("le son sort de la carte", *plays())
        m.press("power")
        pause(2)
        check("il continue écran éteint", *plays())
        m.press("power")
        pause(1)
        seen = m.screenshot()
        button = next((y for y in range(210, 500) if seen(*unit(296, y)) == "2a3036"), None)
        check("l'écran verrouillé a un bouton pause", button, button)
        tap(m, 308, button + 4)
        m.expect(b"interface: plus rien ne joue")
        kept = json.loads(said(m, "cat /data/donnees/musique/lecture.json"))
        check("elle sait où reprendre", kept["file"] == "grues.mp3" and kept["place"] > 10, kept)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


def dictaphone():
    """Le micro : un accord, un témoin à l'écran, un enregistrement gardé, même écran éteint."""
    print("--- dictaphone", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        here = lambda name: os.path.join(folder, name)
        disk = here("data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "dictaphone", here("dictaphone.rustine")], check=True)
        with open(here("reglages"), "w") as file:
            file.write(SETTINGS)
        for command in ("mkdir applis", f"write {here('reglages')} reglages",
                        f"write {here('dictaphone.rustine')} applis/dictaphone.rustine"):
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)
        m = Machine(disk=disk)
        m.expect(b"interface: appli dictaphone installee")
        pause(3)
        m.send(b"\n")
        m.expect(PROMPT)
        # Le micro du Wiko est la deuxième entrée de sa carte. Celle d'ici n'en a qu'une.
        said(m, "ln -s pcmC0D0c /dev/snd/pcmC0D1c")
        held = lambda: "pcmC0D0c" in said(m, "ls -l /proc/[0-9]*/fd | grep snd")

        def lit():
            """Le micro orange, à droite de l'heure."""
            seen = m.screenshot()
            return any(seen(*unit(x, y)) == "ff6b2c" for x in range(60, 134) for y in range(6, 26))

        def size():
            out = said(m, "cat /data/donnees/dictaphone/voix/* | wc -c")
            return int(re.search(r"\d+", out)[0])

        open_app(m, "Dictaphone")
        pause(1)
        tap(m, 180, 692)  # le micro
        pause(1)
        check("sans accord, rien n'écoute", not held() and not lit())
        tap(m, 265, 740)  # « Autoriser »
        m.expect(b"interface: micro pour dictaphone : oui")
        pause(1)  # elle redémarre
        groups, filtered = status_of(m, "/data/applis/dictaphone/appli")
        check("elle n'a ni internet ni la carte son", groups == "" and filtered == "2", (groups, filtered))
        tap(m, 180, 692)
        m.expect(b"interface: dictaphone ecoute le micro")
        pause(4)
        check("le micro est allumé", held(), m.tail())
        check("l'écran le montre", lit())
        m.press("power")
        pause(7)
        first = size()
        pause(8)
        last = size()
        # 48 000 octets par seconde, écrits toutes les cinq secondes.
        check("il enregistre écran éteint", last - first > 200_000, (first, last))
        m.press("power")
        pause(1)
        check("l'écran verrouillé le montre aussi", lit())
        unlock(m)
        pause(1)
        tap(m, 276, 684)  # pause
        m.expect(b"interface: dictaphone n'ecoute plus")
        pause(1)
        check("en pause, le micro est éteint", not held() and not lit())
        tap(m, 180, 684)  # garder
        pause(1)
        name = said(m, "ls /data/donnees/dictaphone/voix")
        head = said(m, "head -c 12 /data/donnees/dictaphone/voix/*.wav")
        check("l'enregistrement est gardé", re.fullmatch(r"\d+\.wav", name) and head.startswith("RIFF"), (name, head))
        tap(m, 312, 128)  # écouter
        m.expect(b"interface: Dictaphone joue")
        m.screenshot()
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


def write_book(path):
    """Un livre EPUB inventé : quarante chapitres, neuf cent mille lettres."""
    line = "Le gardien montait chaque soir les deux cents marches, et il allumait la lampe. "
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as book:
        book.writestr("META-INF/container.xml", '<container><rootfile full-path="livre.opf"/></container>')
        items = "".join(f'<item id="c{n}" href="{n}.xhtml"/>' for n in range(40))
        spine = "".join(f'<itemref idref="c{n}"/>' for n in range(40))
        book.writestr("livre.opf", f"<package><dc:title>Le phare</dc:title><manifest>{items}</manifest><spine>{spine}</spine></package>")
        for n in range(40):
            text = f"<p>{line * 6}</p>" * 46
            book.writestr(f"{n}.xhtml", f"<html><body><h1>Nuit {n + 1}</h1>{text}</body></html>")


def reading():
    """Un livre reçu se range sur l'étagère, s'ouvre, et garde sa page."""
    print("--- lecture", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        here = lambda name: os.path.join(folder, name)
        disk = here("data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "lecture", here("lecture.rustine")], check=True)
        with open(here("reglages"), "w") as file:
            file.write(SETTINGS)
        write_book(here("phare.epub"))
        with open(here("vieux.txt"), "wb") as file:
            file.write("Un seul chapitre, très long.\r\n".encode("cp1252") * 20000)
        for command in ("mkdir applis", "mkdir fichiers", "mkdir fichiers/recus", f"write {here('reglages')} reglages",
                        f"write {here('lecture.rustine')} applis/lecture.rustine",
                        *(f"write {here(name)} fichiers/recus/{name}" for name in ("phare.epub", "vieux.txt"))):
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)
        m = Machine(disk=disk)
        m.expect(b"interface: appli lecture installee")
        pause(3)
        m.send(b"\n")
        m.expect(PROMPT)
        kept = lambda: json.loads(said(m, "cat /data/donnees/lecture/marque-pages.json"))

        open_app(m, "Lecture")
        pause(2)
        tap(m, 265, 740)  # « Autoriser »
        m.expect(b"interface: fichiers pour lecture : oui")
        pause(8)  # elle redémarre, et ouvre les deux livres
        shelf = json.loads(said(m, "cat /data/donnees/lecture/etagere.json"))
        check("les deux livres sont rangés", [shelf[name]["card"] and shelf[name]["card"]["title"] for name in sorted(shelf)]
              == ["Le phare", "vieux"], shelf)
        tap(m, 45, 250)  # « Le phare »
        pause(4)
        check("le livre s'ouvre, avec sa pastille au premier point", shows(m, unit(28, 724), "ff6b2c"))
        for _ in range(3):
            tap(m, 300, 400)
            pause(1)
        place = kept()["places"]["phare.epub"]
        check("la page se tourne, et elle est notée", place["chapter"] == 0 and place["letter"] > 800, place)
        memory = int(re.search(r"VmHWM:\s*(\d+)", said(m, "grep VmHWM /proc/$(pidof appli)/status"))[1])
        check("un livre tient dans moins de 60 Mo", memory < 60000, f"{memory} Ko")
        tap(m, 28, 60)  # la flèche
        pause(1)
        tap(m, 95, 250)  # « vieux »
        pause(8)
        tap(m, 300, 400)
        pause(1)
        place = kept()["places"].get("vieux.txt")
        check("un texte d'un seul tenant s'ouvre aussi", place and place["letter"] > 100, place)
        m.screenshot()
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


# Les chiffres du code de Dépôt, réduits à six colonnes et huit lignes.
DIGITS = {0x39ecf3cf379e: 0, 0x3fffcf3cf3cf: 1, 0x7bfcc319ce3f: 2, 0xf8631c0c3ede: 3, 0x38e792dbf1c2: 4,
          0xffec3f4c3fde: 5, 0x79fc36ef37de: 6, 0xfff18630c718: 7, 0x7bfcde7b3fde: 8, 0x7becf76c3fde: 9}


def read_code(m):
    """Lit le code de Dépôt sur l'écran, où il est seul à être écrit. None si deux chiffres se touchent."""
    seen = m.screenshot()
    ink = [[seen(x, y)[0] > "8" or seen(x, y)[0] in "abcdef" for x in range(440)] for y in range(720, 848)]
    digits, start = [], None
    for x in range(440):
        if any(line[x] for line in ink):
            start = x if start is None else start
        elif start is not None:
            digits.append((start, x))
            start = None
    if len(digits) != 4:
        return None
    code = ""
    for left, right in digits:
        rows = [y for y, line in enumerate(ink) if any(line[left:right])]
        top, high, wide = rows[0], rows[-1] + 1 - rows[0], right - left
        shape = 0
        for row in range(8):
            for column in range(6):
                cell = [ink[y][x] for y in range(top + high * row // 8, top + high * (row + 1) // 8)
                        for x in range(left + wide * column // 6, left + wide * (column + 1) // 6)]
                shape = shape * 2 + (2 * sum(cell) > len(cell))
        code += str(DIGITS[min(DIGITS, key=lambda known: (known ^ shape).bit_count())])
    return code


def deposit():
    """Un fichier envoyé par le réseau depuis cet ordinateur, puis repris, porte ouverte puis fermée."""
    print("--- depot", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        disk = os.path.join(folder, "data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        # Dépôt laisse toujours 200 Mo au téléphone.
        os.truncate(disk, 400 << 20)
        subprocess.run(["resize2fs", disk], check=True, capture_output=True)
        with open(os.path.join(folder, "reglages"), "w") as file:
            file.write(SETTINGS)
        subprocess.run(["debugfs", "-w", "-R", f"write {folder}/reglages reglages", disk], check=True, capture_output=True)
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            port = free.getsockname()[1]
        m = Machine(disk=disk, port=str(port))
        m.expect(b"interface: entree event0")
        m.send(b"\n")
        m.expect(PROMPT)
        pause(3)

        def ask(method, path, body=None, cookie=""):
            """Comme le navigateur, qui croit parler à l'adresse du téléphone."""
            link = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
            try:
                link.request(method, path, body, {"Host": "10.0.2.15", "Cookie": cookie})
                answer = link.getresponse()
                return answer.status, answer.read(), answer.getheader("Set-Cookie", "")
            except OSError:
                return 0, b"", ""
            finally:
                link.close()

        open_app(m, "Dépôt")
        check("sans réseau, elle propose d'en choisir un", shows(m, unit(40, 740), "ff6b2c"))
        m.sh("ifconfig eth0 10.0.2.15; route add default gw 10.0.2.2")
        check("le réseau revient, et la porte s'ouvre seule", shows(m, unit(40, 740), "14171a") and shows(m, unit(214, 162), "ff6b2c"))
        groups, _ = status_of(m, "/applis/depot/appli")
        check("elle a internet et les fichiers reçus sans le demander", groups == "3003 9001 9002", groups)
        status, page, _ = ask("GET", "/")
        check("l'ordinateur ouvre la page", status == 200 and b"page.js" in page, status)
        status, _, _ = ask("GET", "/etat")
        check("sans le code, il ne voit rien", status == 403, status)

        # Le code n'est nulle part ailleurs qu'à l'écran : il faut le lire là.
        while not (digits := read_code(m)):
            tap(m, 180, 740)  # « Fermer la porte »
            check("la porte se ferme d'un appui", shows(m, unit(40, 740), "ff6b2c"))
            tap(m, 180, 740)  # « Ouvrir la porte », avec un autre code
            check("et se rouvre", shows(m, unit(40, 740), "14171a"))
        status, _, cookie = ask("POST", "/code", digits)
        check(f"le code lu à l'écran ({digits}) ouvre la porte", status == 204, status)
        cookie = cookie.split(";")[0]
        song = os.urandom(3_000_000)
        status, _, _ = ask("PUT", "/recu?nom=Quai%207.mp3&rang=1&total=1", song, cookie)
        check("trois millions d'octets arrivent", status == 201, status)
        out = said(m, "date; ls -l /data/fichiers/recus; ls -ld /data/fichiers /data/fichiers/recus")
        check("le fichier est entier, et derrière la porte des applis autorisées", "3000000" in out and "Quai 7.mp3" in out
              and re.search(r"drwxr-x--- .* 9001 .*fichiers", out) and "envoi" not in out, out)
        status, back, _ = ask("GET", "/fichier?nom=Quai%207.mp3", cookie=cookie)
        check("l'ordinateur le reprend, identique", status == 200 and back == song, status)
        check("le téléphone montre ce qu'il a reçu", shows(m, unit(300, 505), "1e2327"))

        m.swipe(0, unit(180, 776), unit(180, 650), unit(180, 500), unit(180, 300))
        m.expect(b"interface: accueil")
        pause(2)
        status, _, _ = ask("GET", "/etat", cookie=cookie)
        check("la porte se ferme quand on quitte l'écran", status == 0, status)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")
        check("arrêt propre", "Kernel panic" not in m.log.decode(errors="replace"))


def store():
    """Le magasin, avec deux applis de la vraie liste du dépôt, lues sur le disque au lieu de GitHub."""
    print("--- magasin", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        shop = os.path.join(HERE, "..", "magasin")
        disk, trial = os.path.join(folder, "data.img"), os.path.join(folder, "magasin.rustine")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        subprocess.run([os.path.join(HERE, "..", "applis", "fabriquer.sh"), "magasin", trial], check=True,
                       env={**os.environ, "RUSTINE_FONCTIONS": "essai"})
        with open(os.path.join(folder, "reglages"), "w") as file:
            file.write(SETTINGS)
        # Ce que la calculatrice livrée avec l'image d'avant a laissé.
        with open(os.path.join(folder, "ruban"), "w") as file:
            file.write("ancien ruban")
        # Deux applis seulement : la place des affiches ne change pas quand le magasin grandit.
        with open(os.path.join(shop, "liste.json")) as file:
            listing = json.load(file)
        listing["applis"] = [app for app in listing["applis"] if app["id"] in ("calculatrice", "meteo")]
        with open(os.path.join(folder, "liste.json"), "w") as file:
            json.dump(listing, file)
        commands = ["mkdir essai", "mkdir donnees", "mkdir donnees/calculatrice", f"write {folder}/reglages reglages",
                    f"write {folder}/ruban donnees/calculatrice/ruban", f"write {trial} essai/magasin.tar",
                    f"write {folder}/liste.json essai/liste.json",
                    *(f"write {shop}/{name} essai/{name}" for name in os.listdir(shop) if name != "liste.json")]
        for command in commands:
            subprocess.run(["debugfs", "-w", "-R", command, disk], check=True, capture_output=True)

        m = Machine(disk=disk)
        m.expect(b"interface: entree event0")
        m.send(b"\n")
        m.expect(PROMPT)
        pause(3)
        out = said(m, "cd /applis/magasin; tar -x -f /data/essai/magasin.tar appli; grep -c data/essai appli; cd /")
        check("le magasin d'essai est en place", out and out.split() != ["0"], out)
        pause(2)
        check("l'accueil est affiché", shows(m, unit(42, 518), "ffd23f"))

        def install(y):
            """Ouvre la fiche à cette hauteur, et dit oui."""
            tap(m, 100, y)
            pause(1)
            tap(m, 180, 740)  # « Installer »
            pause(1)
            tap(m, 265, 740)  # « Installer », demandé par le système

        open_app(m, "Magasin")
        check("la liste montre ses affiches", shows(m, unit(300, 110), "ffd23f"))
        seen = status_of(m, "/applis/magasin/appli")
        check("le magasin a internet sans le demander", seen == ("3003", "0"), seen)
        install(200)
        check("le cadran remplace la fiche", shows(m, unit(300, 110), "14171a", 4))
        m.expect(b"interface: magasin : calculatrice change")
        check("la fiche dit que l'appli est installée", shows(m, unit(265, 720), "ff6b2c") and shows(m, unit(28, 242), "ffd23f"))
        out = said(m, "cat /data/*/calculatrice/ruban")
        check("elle retrouve ses fichiers d'avant", out.startswith("ancien ruban"), out)
        out = said(m, "ls /data/donnees/magasin")
        check("le magasin ne garde pas le paquet", not out, out)
        tap(m, 265, 740)  # « Ouvrir »
        m.expect(b"interface: ouvre Calculatrice")
        pause(1)
        user = user_of(m, "/data/applis/calculatrice/appli")
        check("l'appli téléchargée a son utilisateur", user and user >= 10000, user)
        m.screenshot()

        open_app_from_home = lambda name: (tap(m, *BACK), m.expect(b"interface: accueil"), pause(1), open_app(m, name), pause(1))
        open_app_from_home("Magasin")
        tap(m, *BACK)  # la fiche
        pause(1)
        install(200)  # la météo : ce qui manque passe devant
        pause(0.3)
        m.swipe(0, unit(180, 776), unit(180, 650), unit(180, 500), unit(180, 300))
        m.expect(b"interface: accueil")
        m.expect(b"interface: magasin : meteo change")
        check("quitter le magasin n'arrête pas le téléchargement", True)
        out = said(m, "ls /data/applis")
        check("les deux applis sont là", out.split() == ["calculatrice", "meteo"], out)
        check("elles ont pris les places libres de l'accueil", shows(m, unit(156, 624), "ffd23f") and shows(m, unit(270, 624), "ffd23f"))

        open_app(m, "Magasin")
        pause(1)
        tap(m, *BACK)
        pause(1)
        tap(m, 100, 200)
        pause(1)
        tap(m, 95, 740)  # « Retirer »
        check("retirer propose de garder les fichiers", shows(m, unit(300, 657), "ffa3b1"))
        tap(m, 180, 622)  # « Retirer, garder ses fichiers »
        m.expect(b"interface: magasin : calculatrice change")
        out = said(m, "ls /data/applis; cat /data/*/calculatrice/ruban")
        check("l'appli part, ses fichiers restent", out.split() == ["meteo", "ancien", "ruban"], out)
        check("la fiche propose de la reprendre", shows(m, unit(40, 740), "ff6b2c"))
        tap(m, *BACK)
        pause(1)
        install(200)
        m.expect(b"interface: magasin : calculatrice change")
        pause(1)
        tap(m, 95, 740)
        pause(1)
        tap(m, 180, 682)  # « Retirer et tout effacer »
        m.expect(b"interface: magasin : calculatrice change")
        out = said(m, "ls -a /data/donnees")
        check("tout effacer ne laisse rien", "calculatrice" not in out, out)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")
        check("arrêt propre", "Kernel panic" not in m.log.decode(errors="replace"))


def alarm():
    """Un réveil réglé à l'écran sonne, écran éteint et appli morte, puis encore après un redémarrage."""
    print("--- reveil", flush=True)
    morning = 1798870500  # samedi 2 janvier 2027, 07:15 à Paris

    def start(disk):
        m = Machine(disk=disk)
        m.expect(b"interface: entree event0")
        m.send(b"\n")
        m.expect(PROMPT)
        pause(3)
        return m

    def at(m, seconds):
        """Avance l'horloge du téléphone."""
        m.send(f"date -s @{seconds} > /dev/null\n".encode())

    with tempfile.TemporaryDirectory() as folder:
        disk = os.path.join(folder, "data.img")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        with open(os.path.join(folder, "reglages"), "w") as file:
            file.write(SETTINGS + "volume 0\n")
        subprocess.run(["debugfs", "-w", "-R", f"write {folder}/reglages reglages", disk], check=True, capture_output=True)

        m = start(disk)
        at(m, 1798837200)  # la veille, 22:00 : ce noyau démarre en 1970
        pause(2)
        open_app(m, "Réveil")
        pause(1)
        tap(m, 180, 740)  # « Ajouter un réveil »
        pause(1)
        tap(m, 302, 269)  # 7 h, puis le cadran passe aux minutes
        pause(0.5)
        tap(m, 306, 236)  # 15
        pause(0.5)
        tap(m, 180, 740)  # « Ajouter »
        m.expect(b"interface: reveils : 1")
        pause(1)
        out = m.sh("cat /data/reveils")
        check("le réveil est confié au système", f"reveil 435 0 {morning}" in out, out)
        tap(m, *BACK)
        m.expect(b"interface: accueil")
        m.press("power")
        m.expect(b"interface: ecran eteint")
        m.send(b"killall -9 appli\n")
        m.expect(b"interface: reveil terminee")
        at(m, morning - 4)
        m.expect(b"interface: reveil de 07:15")
        m.expect(b"interface: ecran rallume")
        check("il sonne à l'heure, écran éteint et appli arrêtée", shows(m, unit(30, 500), "ff6b2c"))
        m.send(b"\n")
        m.expect(PROMPT)
        out = m.sh("ls -l /proc/$(pidof interface)/fd")
        check("on l'entend même avec les sons coupés", "pcmC0D0p" in out, out)
        pause(1)  # un appui trop rapide visait l'écran d'avant
        tap(m, 180, 644)  # « Encore 10 minutes »
        m.expect(b"interface: reveil repousse")
        m.expect(b"interface: ecran eteint")
        check("« Encore 10 minutes » rend la nuit", True)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")

        m = start(disk)
        at(m, morning + 700)
        m.expect(b"interface: reveil de 07:15")
        pause(1)
        check("après un redémarrage, il sonne encore", shows(m, unit(30, 500), "ff6b2c"))
        tap(m, 180, 732)  # « Arrêter »
        m.expect(b"interface: reveil arrete")
        pause(1)
        check("arrêté, il laisse l'écran verrouillé", shows(m, unit(30, 500), "e9eef0"))
        out = said(m, "cat /data/reveils")
        check("il est réglé", "repousse" not in out and "regle 17988712" in out, out)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")
        check("arrêt propre", "Kernel panic" not in m.log.decode(errors="replace"))


def phone_disk(folder):
    """Fabrique un disque partitionné comme le téléphone : `super`, avec un faux `vendor`, `nvdata`, et nos outils."""
    def ext4(name, content, megabytes, *options):
        path = os.path.join(folder, name + ".ext4")
        subprocess.run(["mkfs.ext4", "-q", *options, "-d", content, path, f"{megabytes}M"], check=True)
        with open(path, "rb") as image:
            return image.read()

    vendor = os.path.join(folder, "vendor")
    os.makedirs(os.path.join(vendor, "lib/modules"))
    with open(os.path.join(vendor, "lib/modules/wmt_drv.ko"), "w") as module:
        module.write("ceci n'est pas un pilote")
    nvdata = os.path.join(folder, "nvdata")
    data = os.path.join(folder, "data")
    os.makedirs(nvdata)
    os.makedirs(data)
    with open(os.path.join(data, "reglages"), "w") as file:
        file.write(SETTINGS)
    vendor = ext4("vendor", vendor, 8)
    start = 2048  # secteur de `vendor` dans `super`
    table = struct.pack("<36s4I", b"vendor", 1, 0, 1, 0) + struct.pack("<QIQI", len(vendor) // 512, 0, start, 0)
    header = struct.pack("<IHHI32sI32s6I", 0x414C5030, 10, 0, 128, b"", len(table), b"", 0, 1, 52, 52, 1, 24)
    parts = {
        "super": b"".join((bytes(4096), struct.pack("<II32sIII", 0x616C4467, 52, b"", 65536, 2, 4096).ljust(8192, b"\0"),
                           (header.ljust(128, b"\0") + table).ljust(start * 512 - 12288, b"\0"), vendor)),
        "nvdata": ext4("nvdata", nvdata, 4),
        "userdata": ext4("data", data, 16, "-L", "RUSTINE"),
        "essai": ext4("essai", os.path.join(HERE, "out", "hostapd"), 32),
    }
    disk = os.path.join(folder, "disque.img")
    layout, place, places = "label: gpt\n", 2048, {}
    for name, data in parts.items():
        layout += f"start={place}, size={len(data) // 512}, name={name}\n"
        places[name], place = place, place + len(data) // 512
    with open(disk, "wb") as image:
        for name, data in parts.items():
            image.seek(places[name] * 512)
            image.write(data)
        image.truncate((place + 2048) * 512)
    subprocess.run(["sfdisk", "-q", disk], input=layout, text=True, check=True)
    return disk


def start_hostapd(m):
    m.send(b"$L/ld-linux-armhf.so.3 --library-path $L/arm-linux-gnueabihf /mnt/usr/sbin/hostapd -B /tmp/b > /tmp/h\n")
    m.expect(PROMPT)


def wifi():
    print("--- Wi-Fi, avec une borne simulée", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        m = Machine(disk=phone_disk(folder))
        m.expect(b"init: stockage : vda3 dans /data")
        m.send(b"\n")
        m.expect(PROMPT)
        # Sans wlan0, il faut démarrer la puce : c'est impossible ici, mais tout ce qui précède doit marcher.
        m.sh("ip link set wlan0 name cache0")
        out = m.sh("wifi; cat /data/wifi.txt")
        check("le pilote est cherché dans la partition vendor", "La radio ne s'allume pas." in out
              and "allumage de la puce radio" in out and "ÉCHEC" in out, out)
        out = m.sh("ls /vendor/lib/modules; mount")
        check("vendor est en lecture seule", "wmt_drv.ko" in out and re.search(r"/vendor type ext4 \(ro,", out), out)
        m.sh("ip link set cache0 name wlan0")

        m.sh("mkdir /mnt; mount -t ext4 -o ro /dev/vda4 /mnt")
        m.sh("echo interface=wlan1 > /tmp/b; echo ssid=Chez Ferris >> /tmp/b; echo channel=6 >> /tmp/b")
        m.sh("echo hw_mode=g >> /tmp/b; echo wpa=2 >> /tmp/b; echo wpa_passphrase=rustinesecrete >> /tmp/b")
        m.sh("echo wpa_key_mgmt=WPA-PSK >> /tmp/b; echo rsn_pairwise=CCMP >> /tmp/b; L=/mnt/usr/lib")
        m.sh("echo wpa_group_rekey=20 >> /tmp/b")
        start_hostapd(m)
        m.sh("ifconfig wlan1 10.42.0.1; echo interface wlan1 > /tmp/d; echo start 10.42.0.20 >> /tmp/d")
        m.sh("echo end 10.42.0.20 >> /tmp/d; echo option dns 10.42.0.1 >> /tmp/d; echo lease_file /tmp/l >> /tmp/d")
        m.sh("echo option router 10.42.0.254 >> /tmp/d; touch /tmp/l; busybox udhcpd /tmp/d")
        out = m.sh("wifi")
        check("la borne est trouvée", re.search(r"-\d+ dBm  WPA2 +Chez Ferris", out) and "1 réseau(x)" in out,
              out + m.sh("cat /tmp/h"))

        def connect(password):
            m.send(b"wifi 'Chez Ferris'\n")
            m.expect("(invisible) : ".encode())
            pause(0.5)
            m.send(password + b"\n")
            return m.expect(PROMPT)
        out = connect(b"mauvais-secret")
        check("un mauvais mot de passe est refusé", "Mot de passe refusé." in out, out + m.sh("cat /data/wifi.txt /tmp/h"))
        out = connect(b"rustinesecrete")
        check("connexion WPA2 et adresse IP", "Connecté à Chez Ferris, adresse 10.42.0.20" in out,
              out + m.sh("cat /data/wifi.txt; dmesg | tail -20"))
        out = m.sh("cat /etc/resolv.conf; route -n; ls -ld /run/wifi /data/wifi/*")
        check("DNS et route en place, fichiers privés", "nameserver 10.42.0.1" in out and re.search(r"0\.0\.0\.0 +10\.42\.0\.254", out)
              and "drwx------" in out and re.search(r"-rw-------.*/data/wifi/reseaux", out), out)
        m.sh("killall hostapd ld-linux-armhf.so.3")
        m.expect(b"wifi: connexion rompue")
        m.send(b"\n")
        m.expect(PROMPT)
        start_hostapd(m)
        m.sh("ifconfig wlan1 10.42.0.1")
        m.expect(b"wifi: adresse obtenue")
        check("la connexion est reprise toute seule", True)
        pause(25)
        m.send(b"\n")
        m.expect(PROMPT)
        out = m.sh("wifi; dmesg | grep -c 'connexion rompue'")
        check("la connexion tient quand la borne change de clé de groupe", "(connu)" in out and "adresse 10.42.0.20" in out
              and re.search(r"^2\r?$", out, re.M), out)  # mauvais mot de passe, puis borne éteinte
        m.send(b"killall wifi\n")
        m.expect(b"wifi: adresse obtenue")
        check("arrêté proprement, le Wi-Fi revient et se reconnecte", True)
        m.send(b"killall -9 wifi\n")
        m.expect(b"wifi: le dernier allumage a mal fini")
        m.send(b"\n")
        m.expect(PROMPT)
        out = m.sh("sleep 1; ps | grep -v grep | grep udhcpc; cat /run/wifi/etat")
        check("après un plantage, la radio ne se rallume pas seule", "udhcpc -f" not in out and "eteint" in out, out)
        m.sh("wifi --oublier 'Chez Ferris'")
        open_app(m, "Réglages")
        tap(m, 120, 156)  # « Wi-Fi »
        pause(1)
        tap(m, 300, 128)  # l'interrupteur
        m.expect(b"a portee")
        pause(1)
        tap(m, 100, 244)  # premier réseau
        pause(1)
        type_text(m, "rustinesecrete\n")
        m.expect(b"wifi: adresse obtenue")
        check("connexion depuis les réglages, mot de passe tapé à l'écran", True)
        m.send(b"\n")
        m.expect(PROMPT)
        out = m.sh("dmesg; cat /data/wifi.txt /data/journal.txt")
        check("ni mot de passe ni nom de réseau dans les journaux", "rustinesecrete" not in out and "Ferris" not in out
              and "mauvais-secret" not in out, out)


def mobile():
    print("--- réseau mobile", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        disk, settings = os.path.join(folder, "data.img"), os.path.join(folder, "reglages")
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        with open(settings, "w") as file:
            file.write(SETTINGS)
        subprocess.run(["debugfs", "-w", "-R", f"write {settings} reglages", disk], check=True, capture_output=True)
        m = Machine(disk=disk)
        m.expect(b"interface: entree event0")
        m.send(b"\n")
        m.expect(PROMPT)
        pause(6)
        open_app(m, "Réglages")
        pause(1)
        tap(m, 120, 220)  # « Réseau mobile »
        pause(1)
        check("la puce ne se réveille pas toute seule", "endormie" in m.sh("cat /run/modem/etat") and not "modem.txt" in m.sh("ls /data"))
        m.send(b"\n")
        tap(m, 300, 128)  # l'interrupteur
        # Ce noyau n'a pas le pilote de la puce.
        m.expect(b"modem: echec : Le noyau ne montre pas de puce mobile.")
        m.send(b"\n")
        m.expect(PROMPT)
        out = m.sh("sleep 2; cat /run/modem/etat; ls -ld /run/modem /data/modem; ls /data/modem; ps")
        check("l'échec est expliqué, et rien ne reste en marche", "probleme\tLe noyau ne montre pas" in out
              and out.count("drwx------") == 2 and "essai" not in out and "--reveil" not in out and "modem --service" in out, out)
        tap(m, 180, 740)  # « Copier le compte rendu »
        pause(1)
        out = m.sh("ls -l /data/fichiers/recus; cat /data/fichiers/recus/reseau-mobile.txt")
        check("le compte rendu est dans Dépôt", "-rw-rw-r--" in out and "Le noyau ne montre pas" in out, out)
        # Un réveil réussi, écrit à la main.
        m.sh("printf 'etape\\treveillee\\ncarte\\tabsente\\nversion\\tESSAI\\n' > /run/modem/etat")
        pause(3)
        check("la page suit la puce", shows(m, unit(312, 128), "ff6b2c"))
        m.sh("touch /data/modem/essai")
        m.send(b"killall -9 modem\n")
        m.expect(b"modem: le dernier reveil a ete interrompu")
        m.send(b"\n")
        m.expect(PROMPT)
        out = m.sh("sleep 1; cat /run/modem/etat; ls /data/modem")
        check("un réveil interrompu se dit, et ne recommence pas seul", "endormie" in out and "probleme" in out and "essai" not in out, out)


def sms():
    print("--- SMS", flush=True)
    with tempfile.TemporaryDirectory() as folder:
        disk, settings, path = (os.path.join(folder, name) for name in ("data.img", "reglages", "puce"))
        subprocess.run([os.path.join(HERE, "..", "telephone", "fabriquer_data.sh"), disk], check=True)
        with open(settings, "w") as file:
            file.write(SETTINGS)
        subprocess.run(["debugfs", "-w", "-R", f"write {settings} reglages", disk], check=True, capture_output=True)

        def start(chip):
            m = Machine(disk=disk, chip=path)
            chip.start()
            m.expect(b"interface: entree event0")
            m.send(b"\n")
            m.expect(PROMPT)
            return m

        def settled(wanted, seconds=20):
            """Attend que ce soit vrai."""
            end = time.time() + seconds
            while not (found := wanted()) and time.time() < end:
                time.sleep(0.3)
            return found

        def code(digits):
            """Tape un code de la carte SIM, et le valide."""
            for digit in map(int, digits):
                tap(m, *((180, 672) if digit == 0 else (68 + 112 * ((digit - 1) % 3), 456 + 72 * ((digit - 1) // 3))))
                pause(0.15)
            tap(m, 292, 672)

        def kept(text):
            """Les messages gardés, s'il y a ce texte dedans."""
            out = said(m, "cat /data/messages/messages.txt")
            return out if text in out else ""

        chip = Chip(path, pin="1234")
        m = start(chip)
        pause(5)
        open_app(m, "Réglages")
        pause(1)
        tap(m, 120, 220)  # « Réseau mobile »
        pause(1)
        tap(m, 300, 128)  # l'interrupteur
        m.expect(b"modem: carte SIM : Pin")
        pause(3)
        tap(m, 180, 180)  # « Taper le code », dans l'alerte
        pause(1)
        code("0000")
        settled(lambda: chip.tries == 2)
        pause(1)
        check("un mauvais code se dit, et ne se redonne pas", chip.tries == 2 and shows(m, (43, 306), "ffa3b1"), chip.commands)
        code("1234")
        found = settled(lambda: "AT+CFUN=1" in chip.commands)
        check("le bon code allume l'antenne, et jamais avant", found and "AT+CFUN=1" not in chip.commands[:chip.commands.index('AT+CPIN="1234"')], chip.commands)
        chip.covered = True
        m.expect(b"modem: reseau : Reseau Essai")
        chip.receive("33639980110", "Salut ! On se retrouve où ?")
        check("le tout premier SMS s'annonce", shows(m, unit(180, 92), "87929a") and not chip.stored, (m.tail(), chip.stored))
        pause(1)  # elle finit de descendre
        tap(m, 180, 200)  # « Lire »
        m.expect(b"interface: ouvre Messages")
        m.send(b"\n")
        m.expect(PROMPT)
        out = kept("retrouve")
        check("il est gardé comme non lu", "nouveau" in out and "+33639980110" in out, out)
        pause(2)
        tap(m, 180, 120)  # la conversation
        check("l'ouvrir le marque lu", settled(lambda: "\tlu\t" in kept("retrouve")), m.tail())
        m.send(b"\n")
        m.expect(PROMPT)
        tap(m, 150, 740)  # le champ
        pause(1)
        type_text(m, "oui merci")
        pause(1)
        tap(m, 326, 468)  # envoyer
        settled(lambda: chip.sent)
        check("la réponse part, avec sa majuscule", chip.sent == [("0639980110", "Oui merci")] and settled(lambda: "parti" in kept("Oui merci")), chip.sent)
        chip.refused = "0639980110"
        type_text(m, "encore")
        pause(1)
        tap(m, 326, 468)
        check("un refus du réseau se voit", settled(lambda: "rate" in kept("Encore")), said(m, "cat /data/messages/messages.txt"))
        chip.refused, chip.covered = "", False
        m.expect(b"modem: reseau : aucun", timeout=60)
        type_text(m, "plus tard")
        pause(1)
        tap(m, 326, 468)
        check("sans réseau, un message attend", settled(lambda: "attend" in kept("Plus tard")) and len(chip.sent) == 1, chip.sent)
        chip.covered = True
        check("et il part au retour du réseau", settled(lambda: len(chip.sent) == 2, 60) and chip.sent[1][1] == "Plus tard", chip.sent)
        for _ in range(2):  # ferme le clavier, puis la conversation
            tap(m, *BACK)
            pause(1)
        tap(m, 270, 748)  # « Contacts »
        pause(1)
        tap(m, 180, 692)  # « Ajouter quelqu'un »
        pause(1)
        type_text(m, "zoe\n")
        pause(1)
        for digit in "0639980110":
            tap(m, 19.8 + 35.6 * "1234567890".index(digit), 540)
            pause(0.1)
        pause(1)
        tap(m, *BACK)
        pause(1)
        tap(m, 180, 740)  # « Enregistrer »
        check("le carnet se garde", settled(lambda: "Zoe\r\n0639980110" in said(m, "cat /data/carnet/contacts.txt")), m.sh("ls -la /data/carnet"))
        pause(2)
        tap(m, 320, 60)  # « Carte SIM », dans l'en-tête
        pause(1)
        tap(m, 268, 740)  # « Copier »
        found = settled(lambda: "Loïc Marée\r\n+33639980131" in said(m, "cat /data/carnet/contacts.txt"))
        out = said(m, "cat /data/carnet/contacts.txt")
        check("les contacts de la carte SIM rejoignent le carnet, sans doublon", found and out.count("0639980110") == 1, (out, chip.commands[-12:]))
        check("et la puce retrouve son alphabet", not chip.wide, chip.commands[-12:])
        tap(m, 180, 740)  # « Compris »
        pause(1)
        chip.receive("33639980131", "À demain 😀👍🏽")
        settled(lambda: kept("demain"))
        pause(4)
        tap(m, 90, 748)  # « Messages »
        pause(1)
        color = m.screenshot()
        points = [bytes.fromhex(color(x, y)) for x in range(180, 600, 3) for y in range(200, 300, 3)]
        yellow = sum(r > 230 and g > 150 and b < 110 for r, g, b in points)
        check("les émojis se dessinent en couleur", yellow > 20, yellow)
        out = m.sh("ls -l /data/carnet; ls -ld /data/messages /data/carnet; ls -l /data/messages /run/messages; ls -l /run/modem | grep etat; ps -o user,group,args")
        check("les messages ne se lisent que par l'appli et le système", "drwxr-s---" in out and "drwxrws---" in out and out.count("-rw-r-----") == 3, out)
        journal = m.sh("dmesg; cat /data/modem.txt /data/*journal* 2>/dev/null")
        secrets = [word for word in ("1234\"", "retrouve", "Oui merci", "639980110", "639980131", "Loïc") if word in journal]
        check("ni code, ni numéro, ni texte dans les journaux", "carte SIM" in journal and not secrets, secrets)
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")
        check("éteindre le téléphone endort d'abord la puce", chip.commands[-1] == "AT+CFUN=0", chip.commands[-3:])

        # La carte est maintenant bloquée, et le réseau mobile se rallume avec le téléphone.
        chip = Chip(path, pin="1234")
        chip.tries, chip.covered = 0, True
        m = start(chip)
        check("bloquée, la carte le dit", settled(lambda: "carte\tpuk" in said(m, "cat /run/modem/etat")), m.tail())
        pause(2)
        m.screenshot()
        check("le réseau mobile se rallume seul, et les messages sont là", kept("Plus tard"), m.tail())
        m.send(b"poweroff\n")
        m.finish(b"reboot: Power down")


SCENARIOS = {"devtmpfs": with_devtmpfs, "nodevtmpfs": without_devtmpfs, "stockage": storage, "applis": apps, "magasin": store, "rapiece": patchwork, "radio": radio, "depot": deposit, "musique": music, "listes": lists, "rythme": drums, "demineur": mines, "lecture": reading, "dictaphone": dictaphone, "reveil": alarm, "versions": versions, "mise-a-jour": update, "wifi": wifi, "mobile": mobile, "sms": sms}
for name in sys.argv[1:] or SCENARIOS:
    SCENARIOS[name]()
