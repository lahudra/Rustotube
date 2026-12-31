"""Extract only declarative selectors the native CSS matcher can represent."""
from pathlib import Path
import re,sys
out=['! uBlockOrigin/uAssets cosmetic subset (GPL-3.0), filters + privacy + unbreak',
     '! https://github.com/uBlockOrigin/uAssets/tree/master/filters']
for filename in sys.argv[1:]:
    depth=0
    for line in Path(filename).read_text('utf-8').splitlines():
        if line.startswith('!#if'): depth+=1
        if line.startswith('!#endif'): depth-=1
        if depth: continue
        m=re.fullmatch(r'([~a-zA-Z0-9.,-]*)(#@?#)([\w.#> -]{2,150})',line,re.ASCII)
        if not m or not re.search('[.#]',m[3]) or not m[1]:continue
        if not re.fullmatch(r'[a-zA-Z0-9_.#-]+(?:(?: +| *> *)[a-zA-Z0-9_.#-]+)*',m[3]):continue
        out.append(line)
Path(__file__).resolve().parents[2].joinpath('src/ubo/cosmetic.txt').write_text('\n'.join(dict.fromkeys(out))+'\n',encoding='utf8',newline='\n')
