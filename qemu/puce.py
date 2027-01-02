"""Une fausse puce mobile, avec sa carte SIM et son réseau : ce qu'il faut pour essayer les SMS dans QEMU."""
import datetime, re, socket, threading, time

GSM = "@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞ\x1bÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà"


def swapped(digits):
    """Les chiffres d'un numéro, échangés deux par deux comme sur le réseau."""
    digits += "F" * (len(digits) % 2)
    return "".join(digits[i + 1] + digits[i] for i in range(0, len(digits), 2))


def incoming(sender, text, at):
    """Un SMS reçu, tel que la puce le donne."""
    stamp = "".join(swapped(f"{part:02}") for part in (at.year % 100, at.month, at.day, at.hour, at.minute, at.second))
    data = text.encode("utf-16-be")
    assert len(data) <= 140, "un SMS plus long voyage en morceaux"
    return f"0004{len(sender):02X}91{swapped(sender)}0008{stamp}00{len(data):02X}{data.hex()}".upper()


def outgoing(sms):
    """Le numéro et le texte d'un SMS que le téléphone envoie."""
    octets = bytes.fromhex(sms)
    at = 1 + octets[0]  # le centre de messages
    first, count = octets[at], octets[at + 2]
    half = (count + 1) // 2
    number = swapped(octets[at + 4:at + 4 + half].hex().upper())[:count]
    at += 4 + half
    coding = octets[at + 1]
    at += 2 + (1 if first & 0x18 else 0)
    length, data = octets[at], octets[at + 1:]
    head = data[0] + 1 if first & 0x40 else 0
    if coding & 0x0C == 0x08:
        return number, data[head:length].decode("utf-16-be")
    bits = int.from_bytes(data, "little")
    letters = [bits >> (7 * i) & 0x7F for i in range(-(-head * 8 // 7), length)]
    return number, "".join(GSM[letter] for letter in letters)


class Chip:
    """Répond aux commandes du téléphone par le port que QEMU offre dans `path`."""

    def __init__(self, path, pin="", puk="87654321"):
        self.path, self.pin, self.puk = path, pin, puk
        self.locked, self.tries, self.puk_tries = bool(pin), 3, 10
        self.antenna = self.covered = self.wide = False
        self.commands, self.sent, self.stored, self.place = [], [], {}, 0
        self.link = None
        # Le réseau refuse tout envoi vers ce numéro.
        self.refused = ""
        # Les contacts de la carte : un numéro et un nom par place.
        self.people = {1: ("0639980110", "Zoé"), 2: ("33639980131", "Loïc Marée"), 77: ("*123#", "Répondeur")}

    def start(self):
        self.link = socket.socket(socket.AF_UNIX)
        while self.link.connect_ex(self.path):
            time.sleep(0.05)  # QEMU démarre
        threading.Thread(target=self.serve, daemon=True).start()

    def serve(self):
        waiting = b""
        try:
            while data := self.link.recv(4096):
                waiting += data
                while found := re.search(rb"[\r\x1a\x1b]", waiting):
                    words, mark, waiting = waiting[:found.start()], found.group(), waiting[found.end():]
                    self.obey(words.decode(), mark)
        except OSError:
            pass  # le téléphone est éteint

    def say(self, *lines):
        self.link.sendall("".join(f"\r\n{line}\r\n" for line in lines).encode())

    def receive(self, sender, text, at=None):
        self.place += 1
        self.stored[self.place] = incoming(sender, text, at or datetime.datetime(2027, 1, 1, 21, 5))
        self.say(f'+CMTI: "ME",{self.place}')

    def obey(self, words, mark):
        if mark == b"\x1a":
            number, text = outgoing(words)
            if number == self.refused:
                return self.say("+CMS ERROR: 38")
            self.sent.append((number, text))
            return self.say("+CMGS: 7", "OK")
        if mark == b"\x1b":
            return None
        self.commands.append(words)
        if words == "AT+CPIN?":
            if not self.locked:
                return self.say("+CPIN: READY", "OK")
            return self.say("+CPIN: SIM PIN" if self.tries else "+CPIN: SIM PUK", "OK")
        if words.startswith("AT+CPIN="):
            return self.unlock(re.findall(r'"(\d+)"', words))
        if words == "AT+EPINC":
            return self.say(f"+EPINC:{self.tries},3,{self.puk_tries},10", "OK")
        if words.startswith("AT+CMGS="):
            return self.link.sendall(b"\r\n> ")
        if words == "AT+CMGL=4":
            lists = [f"+CMGL: {place},0,,{len(sms) // 2 - 1}\r\n{sms}" for place, sms in self.stored.items()]
            return self.say(*lists, "OK")
        if words.startswith("AT+CSCS="):
            self.wide = "UCS2" in words
        if words == "AT+CPBR=?":
            return self.say("+CPBR: (1-250),40,16", "OK")
        if words.startswith("AT+CPBR="):
            low, high = map(int, words[8:].split(","))
            found = [(place, *who) for place, who in self.people.items() if low <= place <= high]
            if not found or not self.wide:
                return self.say("+CME ERROR: 22")
            lists = [f'+CPBR: {place},"{number}",{145 if number.startswith("33") else 129},"{name.encode("utf-16-be").hex().upper()}"' for place, number, name in found]
            return self.say(*lists, "OK")
        if words.startswith("AT+CMGD="):
            self.stored.pop(int(words[8:]), None)
        if words.startswith("AT+CFUN="):
            self.antenna = words.endswith("=1")
        on = self.antenna and self.covered
        answers = {
            "AT+CSCS?": ['+CSCS: "IRA"'],
            "AT+CGMR": ["+CGMR: FAUSSE.PUCE.1"],
            "AT+CIMI": ["001010000000000"],
            "AT+CREG?": [f"+CREG: 0,{int(on)}"],
            "AT+CEREG?": [f"+CEREG: 0,{int(on)}"],
            "AT+COPS?": ['+COPS: 0,0,"Reseau Essai",7'],
            "AT+CSQ": ["+CSQ: 15,99"],
        }
        return self.say(*answers.get(words, []), "OK")

    def unlock(self, codes):
        if len(codes) == 1 and self.tries and codes[0] == self.pin:
            self.locked, self.tries = False, 3
            return self.say("OK")
        if len(codes) == 2 and not self.tries and codes[0] == self.puk:
            self.locked, self.tries, self.pin = False, 3, codes[1]
            return self.say("OK")
        if self.tries:
            self.tries -= 1
        else:
            self.puk_tries -= 1
        return self.say("+CME ERROR: 16")
