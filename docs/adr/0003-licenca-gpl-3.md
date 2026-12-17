# 0003: O projeto inteiro é GPL-3.0; o Komorebi é reimplementado, não portado

Data: 2026-11-23
Status: aceita

## Contexto

As referências do projeto têm licenças diferentes:

- Windows 11 Taskbar Styler e Mac Island & Dock (mods do Windhawk): GPL-3.0.
- YASB: MIT.
- Komorebi: "Komorebi License 2.0.0", que proíbe distribuir obras novas baseadas no software e proíbe uso comercial.

A GPL-3.0 dos dois mods foi conferida no cabeçalho dos arquivos de referência (linha 26 do styler; linhas 17 a 29 do Mac Island & Dock). O Mac Island & Dock inclui código de m417z sob a mesma licença e pede crédito ao autor, como pedido e não como condição da licença. Os temas do styler chegam embutidos no código-fonte publicado sob GPL-3.0; a licença do repositório de origem deles (`windows-11-taskbar-styling-guide`) não foi conferida.

## Decisão

O Koema Comp e o Koema Shell são distribuídos sob GPL-3.0.

O código dos dois mods do Windhawk e do YASB pode ser traduzido para Rust, e os temas do styler podem ser embutidos. Os avisos de copyright do YASB (amnweb e denBot) são mantidos.

**Atualização (2026-12-11):** essa permissão não foi usada. Nenhum código e nenhum tema do YASB ou dos dois mods do Windhawk entrou no projeto: eles serviram só de estudo e de inspiração, e por isso não há aviso de copyright deles a manter.

O código do Komorebi não é lido para tradução nem copiado. O Tiling é uma reimplementação do comportamento, feita a partir da documentação pública e do uso.

## Por quê

GPL-3.0 é a única licença que permite aproveitar o código das duas referências maiores. Uma licença permissiva ou proprietária transformaria quase todo o porte em reimplementação por observação.

## Custo aceito

Quem modificar e redistribuir o Koema tem de abrir o código. O projeto não pode ser relicenciado depois sem reescrever o que foi traduzido dos mods.
