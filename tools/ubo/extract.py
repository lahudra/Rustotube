# Input: uBlockOrigin/uAssets/filters/{filters,privacy,unbreak}.txt
from pathlib import Path
import sys
out=['! Static network subset of uBlockOrigin/uAssets filters, privacy and unbreak (GPL-3.0)',
     '! https://github.com/uBlockOrigin/uAssets/tree/master/filters',
     '||doubleclick.net^$third-party','||googlesyndication.com^$third-party','||google-analytics.com^$third-party','||googletagmanager.com^$third-party','||adservice.google.com^$third-party','||mc.yandex.ru^$third-party','||connect.facebook.net^$third-party']
for filename in sys.argv[1:]:
    depth=0
    for line in Path(filename).read_text('utf-8').splitlines():
        if line.startswith('!#if'):depth+=1
        if line.startswith('!#endif'):depth-=1
        if depth or not line.startswith(('||','@@||')) or '#' in line:continue
        if any(x+'=' in line for x in ('redirect','redirect-rule','csp','removeparam','urltransform','permissions','replace')):continue
        out.append(line)
Path('network.txt').write_text('\n'.join(dict.fromkeys(out))+'\n',encoding='utf-8',newline='\n')
