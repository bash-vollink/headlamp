# data/

`cities.tsv.gz`: the offline gazetteer behind distance answers (`src/answers/gazetteer.rs`),
embedded in the binary. Built from [GeoNames](https://www.geonames.org/) `cities5000`
(every place with population > 5000, about 70k), `admin1CodesASCII.txt` and
`countryInfo.txt`. GeoNames data is licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

Rebuild (download the three files from https://download.geonames.org/export/dump/
into a folder of their own and unzip `cities5000.zip` first):

```bash
python3 -I scripts/build-gazetteer.py <geonames folder> /tmp/cities.tsv
gzip -9 -c /tmp/cities.tsv > src-tauri/data/cities.tsv.gz
```
