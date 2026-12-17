# Avisos de terceiros

O KoemaDE é distribuído sob a GPL-3.0-or-later (arquivo `LICENSE`).

- **Smithay** (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld): partes do Koema Comp derivam dos exemplos `smallvil` e `anvil` do [Smithay](https://github.com/Smithay/smithay). Cada arquivo derivado diz isso na primeira linha; o texto da licença está em `LICENSES/MIT-smithay.txt`. A pasta `vendor/smithay` é uma cópia do Smithay (MIT; `vendor/smithay/LICENSE.txt` e `vendor/smithay/smithay-drm-extras/LICENSE`) com uma correção, descrita em `vendor/README.md`.
- **Dependências**: as bibliotecas Rust listadas em `Cargo.lock` mantêm cada uma a sua licença.
- **Komorebi**: o comportamento do Tiling foi descrito a partir da documentação pública e do uso do [Komorebi](https://github.com/LGUG2Z/komorebi); nenhum código dele está aqui (ADR 0003).
- **Dados de clima**: o Widget de clima consulta o [Open-Meteo](https://open-meteo.com/), e as respostas de exemplo usadas nos testes dele (`crates/koema-shell/tests/weather/fixtures/`) vêm desse serviço, cortadas para os testes. Weather data by Open-Meteo.com, sob a licença [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). A busca de cidades usa dados do [GeoNames](https://www.geonames.org/): Location data based on GeoNames, sob a mesma licença.

## Nome e logotipo

O código é livre (GPL-3.0-or-later), mas os nomes Koema, KoemaOS e KoemaDE, o logotipo e a mascote Biá identificam este projeto. Você pode usá-los para se referir ao projeto, para dizer que algo é compatível com ele ou baseado nele, e em notícias, tutoriais e resenhas. Uma versão modificada que seja distribuída a outras pessoas deve usar outro nome e outro logotipo, para que ninguém a confunda com a original. Em caso de dúvida, pergunte numa issue.
