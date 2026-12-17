# Origem de `tokens.json`

Cópia de `branding/tokens.json` da pasta de identidade visual do KoemaOS (`koema-identidade`, fora deste
repositório), na **versão 2** (campo `versao` do arquivo), sha256
`76f7fdb8d969e212f6bf39e5506b5ae852d7a5e878affd12b9103aac5b60b839`, copiada em 2026-12-13.

É a fonte das cores, dos raios e das sombras dos Temas embutidos (`../themes/koema-escuro.css`,
`../themes/koema-claro.css`) e da paleta do Painel de Configurações (`koema-config`, `appearance.rs`). Os
testes `koema-shell/tests/config_and_themes.rs` e `koema-painel/tests/config_and_themes.rs` leem esta cópia
e falham quando um valor da identidade não é o dos Temas.

Para atualizar: copie o arquivo novo por cima, anote a versão e o sha256 aqui, e deixe os testes dizerem o que
os Temas precisam mudar. Não edite este arquivo à mão: a pasta da identidade é a dona dele.
