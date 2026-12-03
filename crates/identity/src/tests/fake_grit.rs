// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A stand-in for the tree's GRIT, for the tests of the GRIT child process (here and in tests/cli.rs).

/// A stand-in for the tree's GRIT, as small as the script needs: messages come from `<message>` elements, IDs from
/// GRIT's own formula (or a `fake_id` attribute), and what it prints is what GRIT prints while it reads.
pub const FAKE_GRIT: [(&str, &str); 6] = [
    ("tools/grit/grit/__init__.py", ""),
    ("tools/grit/grit/extern/__init__.py", ""),
    ("tools/grit/grit/node/__init__.py", ""),
    (
        "tools/grit/grit/extern/tclib.py",
        "import hashlib\n\
         def _fp(text):\n    n = int(hashlib.md5(text.encode('utf-8')).hexdigest()[:16], 16)\n    \
         return n - (1 << 64) if n & (1 << 63) else n\n\
         def GenerateMessageId(message, meaning=''):\n    fp = _fp(message)\n    if meaning:\n        \
         fp = _fp(meaning) + (fp << 1) + (1 if fp < 0 else 0)\n    return str(fp & 0x7FFFFFFFFFFFFFFF)\n\
         class Placeholder:\n    def __init__(self, presentation):\n        self.presentation = presentation\n    \
         def GetPresentation(self):\n        return self.presentation\n",
    ),
    (
        "tools/grit/grit/node/message.py",
        "class MessageNode:\n    def __init__(self, clique):\n        self.clique = clique\n    \
         def GetCliques(self):\n        return [self.clique]\n",
    ),
    (
        "tools/grit/grit/grd_reader.py",
        "import os, re\nfrom grit.extern import tclib\nfrom grit.node import message\n\
         class Message:\n    def __init__(self, content, meaning):\n        self.content, self.meaning = content, meaning\n    \
         def GetContent(self):\n        return self.content\n    def GetMeaning(self):\n        return self.meaning\n\
         class Clique:\n    def __init__(self, msg, id):\n        self.msg, self.id = msg, id\n    \
         def GetMessage(self):\n        return self.msg\n    def GetId(self):\n        return self.id\n\
         class Root:\n    def __init__(self, nodes):\n        self.nodes = nodes\n    \
         def Preorder(self):\n        return [self] + self.nodes\n\
         def Parse(filename, defines=None, target_platform=None, debug=False):\n    \
         print('fake GRIT read', os.path.basename(filename))\n    \
         text = open(filename, encoding='utf-8').read()\n    \
         if 'raise_error' in text:\n        raise ValueError('a GRIT error')\n    \
         if 'import_missing' in text:\n        import grit.no_such_module\n    \
         nodes = []\n    \
         for attrs, body in re.findall(r'<message ([^>]*)>\\s*(.*?)\\s*</message>', text, re.S):\n        \
         meaning = (re.findall(r'meaning=\"([^\"]*)\"', attrs) or [''])[0]\n        \
         fixed = re.findall(r'fake_id=\"([^\"]*)\"', attrs)\n        content = []\n        \
         for piece in re.split(r'(<ph name=\"[^\"]*\">.*?</ph>)', body):\n            \
         ph = re.match(r'<ph name=\"([^\"]*)\">', piece)\n            \
         if ph:\n                content.append(tclib.Placeholder(ph.group(1)))\n            \
         elif piece:\n                content.append(piece)\n        \
         text_of = ''.join(c if isinstance(c, str) else c.GetPresentation() for c in content)\n        \
         id = fixed[0] if fixed else tclib.GenerateMessageId(text_of, meaning)\n        \
         nodes.append(message.MessageNode(Clique(Message(content, meaning), id)))\n    \
         return Root(nodes)\n",
    ),
];
