# Extensão da Loja do KoemaOS

Para o Firefox e para os navegadores de base Chromium. Quando um download de AppImage começa, ela o interrompe,
apaga o que foi gravado e passa o link à Loja (`koema-loja:appimage?url=<endereço codificado>`), que mostra a
origem e pede confirmação antes de baixar. Um clique direito num link de AppImage ou de página de projeto do
GitHub, GitLab ou Codeberg faz o mesmo ("Instalar com a Loja do KoemaOS").

Ela nunca deixa a pessoa sem o arquivo: o botão da barra mostra os últimos 5 links segurados (só nesta sessão)
com "Abrir na Loja" e "Baixar normalmente" (que não é segurado de novo), e uma chave "Segurar os downloads de
AppImage" (ligada de fábrica). Nada sai do computador e nada é lido das páginas.

## Permissões

| Permissão | Por quê |
|---|---|
| `downloads` | ver que um download de AppImage começou, cancelá-lo, apagá-lo da lista e do disco, e baixá-lo normalmente quando a pessoa pede |
| `contextMenus` | o item do clique direito, só em links |
| `storage` | a chave (no perfil) e os últimos links (só na sessão) |

Não há permissão de site, `tabs`, script de conteúdo, `externally_connectable` nem código remoto; a CSP é
estrita e nenhum texto vira HTML. Janela privada: `incognito: not_allowed`, a extensão não roda lá e os downloads
dali seguem normalmente. O Firefox declara `data_collection_permissions: none`. Mínimos: Firefox 140, Chromium 121.

## Dois pacotes

`./empacotar.sh DESTINO` faz `loja-koemaos-firefox-<versão>.zip` e `loja-koemaos-chromium-<versão>.zip` (zips
determinísticos: mesma fonte, mesmos bytes). O manifesto da fonte carrega nos dois navegadores como está
(`background.scripts` para o Firefox, `service_worker` para o Chromium); cada pacote fica só com a chave do seu
navegador e o do Chromium sem as chaves do Firefox. Nada é enviado a nenhuma loja: as contas são do dono.

## Testes

```
node --test testes/*.test.mjs             # lógica, endereços hostis e manifesto, com um navegador falso
node testes/reais/chromium.mjs  [pasta]   # Brave de verdade, sem janela, perfil descartável
node testes/reais/firefox.mjs   [pasta]   # Firefox de verdade, sem janela, perfil descartável (Marionette)
node testes/reais/fotos.mjs SAIDA [pasta] # as fotos do popup
```

Os testes reais sobem um servidor https local com certificado descartável (aceito só no perfil do teste), um HOME
falso cujo tratador de `koema-loja:` grava o que recebeu, e nada vem da internet. Precisam de `node`, `python3`,
`openssl`, `certutil`, `unzip`, `rsvg-convert` (só para refazer os ícones), `/usr/bin/firefox` e `/usr/bin/brave`.
Os ícones vêm do símbolo do Koema: `rsvg-convert -w N -h N icones/simbolo-claro.svg -o icones/N.png`.
