# Canal de consultas do Koema Comp

O Koema Comp responde perguntas sobre o que está em vigor e aceita comandos sobre as janelas por um socket local. O `koemactl` é a linha de comando dele. O código está em `crates/koema-comp/src/query.rs` e em `crates/koemactl/`, e os testes em `crates/koema-comp/tests/query.rs` e `query_socket.rs` (a consulta `effects`, em `quality.rs`) e em `crates/koemactl/tests/`.

## Onde fica

- Caminho: `$XDG_RUNTIME_DIR/koema-comp.<WAYLAND_DISPLAY>.<pid>.sock`, anunciado na variável `KOEMA_COMP_SOCKET` aos programas que o Koema Comp inicia. Na sessão real a variável também vai para o ambiente de ativação do D-Bus e do systemd do usuário, e volta ao valor anterior quando o Koema Comp sai.
- Sem `XDG_RUNTIME_DIR` não há socket, e o Koema Comp tira a `KOEMA_COMP_SOCKET` que herdou. Variável ausente quer dizer "fora do Koema Comp".
- O socket tem modo 0600, dentro da pasta de execução do usuário (0700). Qualquer programa do usuário pode perguntar e mandar comandos: quem abre o socket já é o próprio usuário (ADR 0001). Nenhum comando executa programas, lê o conteúdo de janelas ou da tela ou muda quem pode ligar o Protocolo Koema. A única consulta que fotografa a tela, a `picture`, fica desligada em toda sessão, e só uma opção de linha de comando do Koema Comp a liga (ver "`picture`", em "Consultas"). O Painel de Configurações não é conferido pelo executável neste canal.
- O arquivo é apagado quando o Koema Comp sai.

## Enquadramento

- Uma requisição é um objeto JSON numa linha, terminada por `\n`. Também vale mandar a última sem `\n` e fechar o lado de escrita.
- Cada requisição recebe uma resposta numa linha, na ordem. A mesma conexão aceita várias.
- Toda resposta traz `"version": 1`. Ela traz `"ok"` com o resultado, ou `"error"` com uma frase em inglês para quem programa, que não é para mostrar ao usuário.
- Requisição com mais de 64 KiB sem `\n`: uma resposta de erro, e a conexão é fechada.
- Cliente que não lê as respostas: quando o buffer do socket enche, a conexão é fechada. O Koema Comp nunca espera um cliente.
- No máximo 32 conexões abertas ao mesmo tempo. Uma a mais é fechada logo. Os assinantes de eventos não entram nessa conta: têm o limite deles, 8.
- Uma conexão que passa 2 segundos sem mandar nada é fechada; a mesma conexão aceita várias requisições, desde que não fique calada por esse tempo entre uma e outra. Um assinante de eventos não tem esse limite.

```
→ {"query":"session"}
← {"version":1,"ok":{"mode":"window","modifier":"alt"}}
→ {"query":"nope"}
← {"version":1,"error":"unknown query \"nope\""}
→ isto não é JSON
← {"version":1,"error":"the request is not JSON: expected value at line 1 column 1"}
→ {"outputs":true}
← {"version":1,"error":"the request has no \"query\""}
→ {"command":"toggle-tiling"}
← {"version":1,"ok":null}
→ {"command":"nope"}
← {"version":1,"error":"unknown command \"nope\""}
```

Do terminal: `printf '{"query":"outputs"}\n' | socat - UNIX-CONNECT:"$KOEMA_COMP_SOCKET"`.

## Consultas

As respostas valem para o momento da pergunta. Para saber das mudanças das Áreas de Trabalho, das janelas e do foco sem perguntar de novo, há a assinatura de eventos (`events`, em "Eventos"). As outras consultas não avisam: pergunte de novo quando precisar.

### `session`

```json
{"mode": "window", "modifier": "alt"}
```

- `mode`: `"window"` (o Koema Comp é uma janela dentro de outra sessão) ou `"real-session"`.
- `modifier`: o modificador dos atalhos e de arrastar janelas, `"alt"` no modo janela e `"super"` na sessão real.

### `outputs`

Todos os monitores conectados, ligados ou não, com os modos que cada um oferece e o arranjo em vigor.

```json
[
  {
    "connector": "DP-1",
    "make": "Dell Inc.",
    "model": "DELL U2720Q",
    "serial": "A1",
    "id": {"make": "Dell Inc.", "model": "DELL U2720Q", "serial": "A1"},
    "enabled": true,
    "modes": [
      {"width": 3840, "height": 2160, "refresh_mhz": 59997, "preferred": true},
      {"width": 1920, "height": 1080, "refresh_mhz": 60000, "preferred": false}
    ],
    "current_mode": 0,
    "logical": {"x": 0, "y": 0, "width": 2560, "height": 1440},
    "scale": 1.5
  },
  {
    "connector": "HDMI-A-1",
    "make": "Unknown",
    "model": "Unknown",
    "serial": "Unknown",
    "id": {"connector": "HDMI-A-1"},
    "enabled": false,
    "modes": [{"width": 1920, "height": 1080, "refresh_mhz": 60000, "preferred": true}],
    "current_mode": null,
    "logical": null,
    "scale": null
  }
]
```

- `id`: a identidade como o Koema Comp a calcula, com as mesmas chaves de `[[arrangement.monitor]]` no `koema-comp.toml`. Pode ser `make`, `model` e `serial`, ou só `connector` quando o monitor não informa os três. Grave-a como veio, sem recalcular.
- `make`, `model` e `serial` são o que o monitor informa, para mostrar ao usuário. A sessão real escreve `"Unknown"` num campo que falta.
- `modes`: tudo o que o monitor oferece. A taxa vem em milésimos de hertz, e `preferred` marca o modo preferido do monitor.
- `current_mode`: o índice em `modes` do modo em uso, ou `null` com o monitor desligado.
- `logical`: posição e tamanho em pixels lógicos (já divididos pela escala), ou `null` com o monitor desligado.
- `scale`: a escala em vigor, ou `null` com o monitor desligado. Se ela é automática, diz o arquivo.
- No modo janela, os monitores são fatias da janela. Cada um oferece um único modo, o tamanho dela.

### `input-devices`

```json
{"keyboards": 1, "mice": 1, "touchpads": 0}
```

- `null` no modo janela, onde os dispositivos são da outra sessão: o Koema Comp não sabe quais há. `null` não quer dizer "nenhum touchpad"; `"touchpads": 0` quer.
- Na sessão real a contagem acompanha o libinput: um dispositivo ligado ou desligado muda a resposta seguinte. Um teclado e mouse num aparelho só conta nos dois.
- Um touchpad é o dispositivo do libinput que aceita toque com dedos. Os outros apontadores, trackpoint e trackball inclusive, contam como mouse.

### `keyboard`

Os layouts do mapa de teclas em vigor, na ordem, e o ativo.

```json
{
  "layouts": [
    {"layout": "br", "variant": "abnt2", "name": "Portuguese (Brazil)"},
    {"layout": "us", "variant": "", "name": "English (US)"}
  ],
  "active": 0
}
```

- `layout` e `variant` são os códigos do XKB. Vêm de `[keyboard] layouts` do `koema-comp.toml`; com a chave vazia, de `XKB_DEFAULT_LAYOUT` e `XKB_DEFAULT_VARIANT`. Se a variável pedia um layout que o XKB não tem, o Koema Comp usa o `us`, e é ele que aparece. São `null` quando o Koema Comp não sabe os códigos: sem a chave e sem a variável, o mapa é o padrão do próprio XKB.
- `name`: o nome legível que o XKB dá ao layout.
- `active`: o índice do layout em uso.

### `effects`

A qualidade dos efeitos: a pedida no arquivo e a que o Koema Comp desenha.

```json
{"quality": "auto", "in_force": "low", "renderer": "llvmpipe (LLVM 21.1.8, 256 bits)"}
```

- `quality`: o valor de `[effects] quality` do `koema-comp.toml`: `"auto"`, `"high"`, `"medium"` ou `"low"`.
- `in_force`: o nível em vigor, `"high"`, `"medium"` ou `"low"`. Com `"auto"`, é o que o Koema Comp escolheu pelo renderizador: `"low"` no desenho por software (llvmpipe, softpipe), `"high"` numa placa de vídeo. A escolha é feita ao iniciar e quando a chave muda, e não muda sozinha no meio da sessão.
- `renderer`: o nome do renderizador, como o OpenGL o informa (`GL_RENDERER`), para o Painel dizer por que o automático escolheu aquele nível. `null` enquanto o Koema Comp não criou o renderizador.
- Depois de gravar a chave, pergunte de novo: o arquivo é relido logo depois de salvo.

### `workspaces`

Cada Área de Trabalho: as de cada monitor na ordem delas, monitor por monitor em ordem de conector, e por último as guardadas enquanto o monitor delas está fora.

```json
[
  {"id": 0, "output": "DP-1", "index": 1, "shown": true, "mode": "tiling", "layout": "bsp",
   "monocle": null, "stack_new_windows": false, "places": [[41, 44], [42]]},
  {"id": 3, "output": "DP-1", "index": 2, "shown": false, "mode": "floating", "layout": null,
   "monocle": null, "stack_new_windows": false, "places": []}
]
```

- `id`: o número da Área de Trabalho, o mesmo enquanto ela existe, em qualquer monitor; é o que o argumento `workspace` de um comando leva. Não é reusado.
- `output`: o conector do monitor onde ela está, como em `outputs`; `null` para uma guardada sem monitor.
- `index`: a posição dela nesse monitor, a partir de 1, como o `workspace` de uma regra do `koema-comp.toml` conta; `null` sem monitor. Muda quando uma Área antes dela é removida.
- `shown`: é a que o monitor mostra.
- `mode`: `"floating"` ou `"tiling"`.
- `layout`: o nome do layout do Tiling dela, como no `koema-comp.toml` ou na pasta `layouts/`; fica guardado enquanto ela está em Flutuante. `null` enquanto o Tiling nunca foi ligado nela.
- `monocle`: o número da janela em monóculo, ou `null`.
- `stack_new_windows`: as janelas novas entram na pilha da janela em foco.
- `places`: os lugares do layout, em ordem, o primeiro o principal. Cada um é a lista dos números das janelas da pilha de lá, a mostrada primeiro; um lugar com uma janela só tem um número. Uma janela do layout que está minimizada, maximizada ou em tela cheia continua na lista. Vazia em Flutuante.

### `windows`

Cada janela do usuário, na tela, numa Área de Trabalho escondida ou minimizada, em ordem de número.

```json
[
  {"id": 41, "app_id": "org.kde.konsole", "title": "fish", "workspace": 0, "floating": false,
   "minimized": false, "maximized": false, "fullscreen": false, "ignored": false, "focused": true}
]
```

- `id`: o número da janela, o mesmo enquanto ela existe; é o que o argumento `window` de um comando leva. Não é reusado enquanto o Koema Comp roda. Uma janela X11 que o aplicativo esconde e mostra de novo volta com outro número.
- `app_id`: o identificador do aplicativo; numa janela X11, a classe. `title`: o título.
- `workspace`: o `id` da Área de Trabalho dela, ou `null` quando ela não está em nenhuma.
- `floating`: está fora do layout: toda janela de uma Área em Flutuante e, numa em Tiling, as que flutuam.
- `minimized`, `maximized`, `fullscreen`: o estado dela.
- `ignored`: uma regra `ignore` do `koema-comp.toml` a deixa fora do Tiling.
- `focused`: tem o foco do teclado; no máximo uma.

### `picture`: desligada no padrão

Grava o próximo quadro desenhado (o do primeiro monitor a desenhar) como imagem PPM no arquivo do `path`. A resposta vem logo; o arquivo aparece quando o quadro é desenhado, e um segundo pedido antes disso troca o caminho.

```
→ {"query":"picture","path":"/tmp/tela.ppm"}
← {"version":1,"ok":null}
```

É a única consulta que lê o que a tela mostra, e qualquer programa do usuário que abra o socket poderia pedi-la, sem aviso e sem o sinal de captura da Barra de Tarefas. Os protocolos de captura do Wayland, ao contrário, só chegam ao portal, e só depois de o usuário escolher o que compartilhar. Por isso ela vem desligada, e uma sessão iniciada sem a opção `--screen-pictures-for-all-apps` na linha de comando do Koema Comp responde

```
← {"version":1,"error":"the picture query is off: start Koema Comp with --screen-pictures-for-all-apps to turn it on"}
```

e não grava nada. A opção só existe na linha de comando: nenhuma chave do `koema-comp.toml` nem variável de ambiente a liga, de modo que um programa do usuário não a liga sozinho. Com ela, o Koema Comp escreve uma linha no log ao iniciar, dizendo que a foto da tela pelo canal está aberta. Serve para diagnóstico e para as provas e os testes; a sessão instalada pelo pacote não a leva.

## Eventos

Uma conexão manda `{"query":"events"}` e passa a ser assinante: recebe o estado inteiro na resposta e, depois, uma linha por mudança, até fechar.

```
→ {"query":"events"}
← {"version":1,"ok":{"workspaces":[…],"windows":[…],"focus":{"window":41,"workspace":0}}}
← {"version":1,"event":"window","window":{"id":42,"app_id":"org.kde.konsole",…}}
← {"version":1,"event":"focus","window":42,"workspace":0}
← {"version":1,"event":"workspace","workspace":{"id":0,"mode":"tiling",…}}
← {"version":1,"event":"window-closed","id":42}
```

- **A resposta.** `workspaces` e `windows` são o que as consultas de mesmo nome respondem; `focus` traz o número da janela com o foco do teclado (`window`, ou `null`) e o da Área de Trabalho sobre a qual os atalhos agem (`workspace`). É de onde o assinante parte: os eventos contam o que muda depois dela, sem buraco entre uma coisa e outra.
- **Depois de `events`, o Koema Comp não lê mais nada dessa conexão.** Para mandar comandos ou outras consultas, abra outra. O assinante pode fechar o lado de escrita dele e continuar ouvindo, com ou sem o `\n` no fim do pedido: `printf '{"query":"events"}\n' | socat -t 86400 - UNIX-CONNECT:"$KOEMA_COMP_SOCKET"` (sem o `-t`, o `socat` sai meio segundo depois de a entrada acabar).
- **Cada linha traz `"version": 1` e `"event"`, o tipo.** Um tipo que o cliente não conhece é para ignorar.
- **Os eventos trazem o objeto inteiro, como está agora, e não a diferença.** Duas mudanças no mesmo objeto entre uma volta e outra do Koema Comp saem numa linha só, com o estado final. Não há eco dos comandos: um comando que não muda nada não gera linha.
- **Ordem, numa mesma volta:** `config-reloaded`, os objetos que mudaram (`workspace`, depois `window`), `focus`, e por último o que saiu (`window-closed`, `workspace-removed`). Nenhuma linha cita um objeto que uma linha anterior disse ter saído.
- **Nada acontecendo, nenhuma linha sai**, e a conexão fica aberta. Um assinante não faz a tela ser redesenhada.
- **No máximo 8 assinantes.** O nono recebe `{"version":1,"error":"there are already 8 subscribers of the events"}` e é fechado; quando um assinante fecha a conexão, o lugar dele fica livre.
- **Assinante que não lê:** quando o buffer do socket enche, a conexão é fechada, sem atrasar o Koema Comp nem os outros. Ele assina de novo e recebe o estado inteiro.

| Evento | Chaves | Quando |
|---|---|---|
| `workspace` | `workspace`: o objeto da consulta `workspaces` | Uma Área de Trabalho foi criada ou mudou: modo, layout, monóculo, lugares do layout e pilhas, "janelas novas entram na pilha", se é a mostrada, o monitor ou a posição nele. |
| `window` | `window`: o objeto da consulta `windows` | Uma janela abriu ou mudou: título, aplicativo, Área de Trabalho, flutuante, minimizada, maximizada, tela cheia. O `focused` do objeto vale para o momento da linha, mas a troca de foco sozinha não gera este evento. |
| `focus` | `window`, `workspace`: os números, ou `null` | O foco do teclado passou a outra janela, ou a nenhuma, ou a Área de Trabalho ativa passou a ser outra. |
| `window-closed` | `id` | A janela não existe mais. |
| `workspace-removed` | `id` | A Área de Trabalho foi removida; as janelas dela aparecem em eventos `window`, com a Área nova. |
| `config-reloaded` |  | O `koema-comp.toml` foi relido, com ou sem erros. O que mudou nas Áreas vem nos eventos seguintes. |

## Comandos

Um comando é um objeto com a chave `"command"`, no lugar de `"query"`; os argumentos, quando houver, são chaves irmãs. A resposta é a mesma: `"ok"` (`null`, quando não há o que dizer) ou `"error"`.

- Os nomes são palavras em inglês com hífen, os mesmos no JSON e na linha do `koemactl`. O nome da ação no `koema-comp.toml` (`toggle_tiling`) não vale.
- Um comando com o nome de uma ação de `[shortcuts]` (com hífen no lugar do sublinhado) tem o efeito do atalho dela, sobre a janela e a Área de Trabalho ativas. Quatro comandos não têm atalho e levam um argumento; os dois dos monitores não têm atalho nem argumento.
- A resposta sai quando as janelas já têm o lugar e o tamanho novos; os aplicativos podem ainda não ter redesenhado.
- Um comando sem o que fazer (nenhuma janela em foco, por exemplo) responde `ok`.
- **`window`.** Os comandos com `window` na coluna do argumento agem sobre a janela desse número (o `id` da consulta `windows`) e não sobre a ativa; sem a chave, sobre a ativa. Eles respondem com a janela sobre a qual agiram, `{"window": 41}`, ou `null` quando não havia janela ativa. Vale para qualquer janela, também uma minimizada ou de uma Área de Trabalho escondida: o comando age lá, a janela continua fora da tela e o foco não muda (regras abaixo).
- **`workspace`.** Os comandos com `workspace` na coluna do argumento agem sobre a Área de Trabalho desse número (o `id` da consulta `workspaces`) e não sobre a ativa; sem a chave, sobre a ativa. Respondem `null`.
- **Numa Área escondida.** Um comando com `window` ou `workspace` age na Área onde a janela está, ou na Área dada, sem trazê-la para a tela: ela continua escondida, a tela não é redesenhada, o foco e o ponteiro ficam onde estão. As janelas recebem o lugar e o tamanho novos na hora; quando a Área for mostrada, já estão no lugar.
- **O foco** só muda quando ficaria numa janela que o comando esconde: se a janela em foco está na Pilha em que o comando mostra outra janela, ou no layout em que o comando põe outra em monóculo, o foco passa para a janela mostrada. Numa Área escondida vale o mesmo para a janela que terá o foco quando ela for mostrada.
- **Janela escondida numa Pilha.** Um comando do Tiling com `window` primeiro mostra essa janela na Pilha dela, como o foco faria, e depois age.
- **Janela minimizada.** `maximize-window`, `restore-window`, os dois de monitor e os dois `send-window-to-…` agem nela e ela continua minimizada. Os comandos do Tiling não têm o que fazer com ela (ela não ocupa lugar no layout) e respondem `ok`.
- **Mover e enviar uma janela fora da tela.** A Área anterior ou seguinte é contada a partir da Área da janela, não da que está na tela. `send-window-to-…` deixa a tela como está; se a Área de destino é a que está na tela, a janela aparece nela, atrás da janela em foco. `move-window-to-…` mostra a Área de destino, com o foco na janela (uma minimizada continua minimizada). Os dois de monitor levam a janela para a Área que o outro monitor mostra: uma janela de Área escondida aparece lá, sem o foco.
- **`new-workspace` com `workspace`** cria a Área depois da Área dada. Se a dada é a que está na tela, vai para a nova, como sem a chave; se é uma escondida, a tela fica como está.
- Não levam `window` nem `workspace`: os quatro `focus-…` de direção, `previous-workspace`, `next-workspace`, `unminimize-window` e `show-desktop`.
- Enquanto uma janela é arrastada com o mouse, um comando de Área de Trabalho não faz nada, com ou sem `workspace`, como o atalho.
- Erros: comando desconhecido (`unknown command "…"`), `"command"` que não é texto (`the "command" is not a string`), e `"query"` junto com `"command"` (`the request has both "query" and "command"`). Com `window` ou `workspace`: um valor que não é número (`"window" is not a number: …`), um número que não existe (`"window": there is no window 99`, `"workspace": there is no workspace 99`) e um comando que não leva a chave (`focus-left does not take "window"`).

| Comando | Argumento | O que faz |
|---|---|---|
| `toggle-tiling` | `workspace`: o número, opcional | Liga ou desliga o Tiling na Área de Trabalho atual. |
| `set-tiling` | `on`: `true` ou `false`; `workspace`: o número, opcional | Liga (`true`) ou desliga (`false`) o Tiling na Área de Trabalho ativa; no `koemactl`, `on` ou `off`. Um script não depende do estado anterior. |
| `set-tiling-layout` | `layout`: o nome; `workspace`: o número, opcional | Põe o layout na Área de Trabalho ativa, pelo nome que ele tem no `koema-comp.toml` (`bsp`, `columns`, …) ou pelo nome de um layout da pasta `layouts/`. Numa Área em Flutuante, vale para quando o Tiling for ligado nela. |
| `next-tiling-layout` | `workspace`: o número, opcional | Passa a Área de Trabalho ao próximo layout do Tiling. |
| `previous-tiling-layout` | `workspace`: o número, opcional | Passa a Área de Trabalho ao layout anterior do Tiling. |
| `focus-left` |  | Passa o foco à janela da esquerda, numa Área em Tiling. |
| `focus-down` |  | Passa o foco à janela de baixo, numa Área em Tiling. |
| `focus-up` |  | Passa o foco à janela de cima, numa Área em Tiling. |
| `focus-right` |  | Passa o foco à janela da direita, numa Área em Tiling. |
| `move-window-left` | `window`: o número, opcional | Troca a janela ativa de lugar com a da esquerda, numa Área em Tiling. |
| `move-window-down` | `window`: o número, opcional | Troca a janela ativa de lugar com a de baixo, numa Área em Tiling. |
| `move-window-up` | `window`: o número, opcional | Troca a janela ativa de lugar com a de cima, numa Área em Tiling. |
| `move-window-right` | `window`: o número, opcional | Troca a janela ativa de lugar com a da direita, numa Área em Tiling. |
| `grow-horizontally` | `window`: o número, opcional | Aumenta a janela ativa na horizontal, numa Área em Tiling. |
| `shrink-horizontally` | `window`: o número, opcional | Diminui a janela ativa na horizontal, numa Área em Tiling. |
| `grow-vertically` | `window`: o número, opcional | Aumenta a janela ativa na vertical, numa Área em Tiling. |
| `shrink-vertically` | `window`: o número, opcional | Diminui a janela ativa na vertical, numa Área em Tiling. |
| `toggle-floating` | `window`: o número, opcional | Tira a janela ativa do layout, flutuando, ou a põe de volta nele, numa Área em Tiling. |
| `toggle-monocle` | `window`: o número, opcional | Mostra só a janela ativa, na área inteira, ou volta ao layout, numa Área em Tiling. |
| `stack-left` | `window`: o número, opcional | Empilha a janela ativa com a da esquerda, numa pilha que ocupa um pedaço só, numa Área em Tiling. |
| `stack-down` | `window`: o número, opcional | Empilha a janela ativa com a de baixo, numa pilha que ocupa um pedaço só, numa Área em Tiling. |
| `stack-up` | `window`: o número, opcional | Empilha a janela ativa com a de cima, numa pilha que ocupa um pedaço só, numa Área em Tiling. |
| `stack-right` | `window`: o número, opcional | Empilha a janela ativa com a da direita, numa pilha que ocupa um pedaço só, numa Área em Tiling. |
| `unstack` | `window`: o número, opcional | Tira a janela ativa da pilha dela, para um pedaço próprio logo depois, numa Área em Tiling. |
| `unstack-all` | `workspace`: o número, opcional | Desfaz todas as pilhas da Área de Trabalho atual, cada janela no seu pedaço, numa Área em Tiling. |
| `stack-all` | `workspace`: o número, opcional | Empilha todas as janelas do layout numa pilha só, mostrando a ativa, numa Área em Tiling. Numa Área que não é a da janela ativa, mostra a que estava na frente nela. |
| `stack-next` | `window`: o número, opcional | Mostra a janela seguinte da pilha da janela ativa, dando a volta, numa Área em Tiling. |
| `stack-previous` | `window`: o número, opcional | Mostra a janela anterior da pilha da janela ativa, dando a volta, numa Área em Tiling. |
| `stack-move-next` | `window`: o número, opcional | Leva a janela ativa uma posição adiante na ordem da pilha dela, numa Área em Tiling. |
| `stack-move-previous` | `window`: o número, opcional | Leva a janela ativa uma posição atrás na ordem da pilha dela, numa Área em Tiling. |
| `toggle-stack-new-windows` | `workspace`: o número, opcional | Liga ou desliga, na Área de Trabalho atual, o modo em que cada janela nova entra na pilha da janela ativa, numa Área em Tiling. |
| `close-window` | `window`: o número, opcional | Fecha a janela ativa. |
| `maximize-window` | `window`: o número, opcional | Maximiza a janela ativa. |
| `restore-window` | `window`: o número, opcional | Restaura a janela ativa. |
| `unminimize-window` |  | Traz de volta a última janela minimizada do monitor. |
| `show-desktop` |  | Mostra a área de trabalho: minimiza todas as janelas à vista da Área de Trabalho do monitor. Pedido de novo sem nada ter mudado (nenhuma janela aberta, fechada, minimizada, devolvida ou enviada a outra Área), devolve as mesmas janelas, na mesma ordem. |
| `window-to-left-monitor` | `window`: o número, opcional | Envia a janela ativa ao monitor da esquerda. |
| `window-to-right-monitor` | `window`: o número, opcional | Envia a janela ativa ao monitor da direita. |
| `new-workspace` | `workspace`: o número, opcional | Cria uma Área de Trabalho depois da atual e vai para ela. |
| `previous-workspace` |  | Vai para a Área de Trabalho anterior. |
| `next-workspace` |  | Vai para a Área de Trabalho seguinte. |
| `remove-workspace` | `workspace`: o número, opcional | Remove a Área de Trabalho atual, ou a do número, mesmo escondida; as janelas dela passam para a vizinha. |
| `focus-workspace` | `workspace`: o número | Vai para a Área de Trabalho do número: o monitor dela passa a mostrá-la. |
| `focus-window` | `window`: o número | Dá o foco à janela do número: traz a Área de Trabalho dela, mostra a janela na pilha dela e a tira de minimizada. |
| `move-window-to-previous-workspace` | `window`: o número, opcional | Move a janela ativa para a Área de Trabalho anterior e vai junto. |
| `move-window-to-next-workspace` | `window`: o número, opcional | Move a janela ativa para a Área de Trabalho seguinte e vai junto. |
| `send-window-to-previous-workspace` | `window`: o número, opcional | Envia a janela ativa à Área de Trabalho anterior, sem ir junto. |
| `send-window-to-next-workspace` | `window`: o número, opcional | Envia a janela ativa à Área de Trabalho seguinte, sem ir junto. |
| `power-off-monitors` |  | Apaga todos os monitores: nada é desenhado e nenhum aplicativo é chamado a desenhar. Acendem sozinhos na primeira tecla ou botão apertado, no primeiro movimento ou toque, que segue para quem o receberia. |
| `power-on-monitors` |  | Acende os monitores de novo. |

Erros dos argumentos: `focus-window: "window" is missing`; `focus-workspace: "workspace" is missing`; `set-tiling: "on" is missing, or is not true or false`; `set-tiling-layout: "layout" is missing, or is not a string`; e `unknown layout "…"`, seguido dos nomes que valem, com os da pasta. No modo janela, `power-off-monitors` responde `there is no monitor to turn off in the window mode`: a tela é da sessão de fora.

Com a opção ligada e os monitores apagados, a consulta `picture` responde sem acendê-los.

`screen-share-rate`, com `"fps"` 30 ou 60, diz o ritmo da próxima sessão de compartilhamento de tela que o portal abrir (30 se ninguém disse). Só a conexão do Painel de Configurações (o programa `koema-painel` ao lado do `koema-comp`) é atendida; para qualquer outra o nome é desconhecido. Quem diz é a janela "Compartilhar a tela", antes de o portal ouvir a escolha.

**Com a sessão bloqueada**, toda consulta (a `picture`, mesmo com a opção ligada, e a assinatura de eventos também) e todo comando recebem `the session is locked`, menos `power-off-monitors` e `power-on-monitors`, que o programa de ociosidade roda logo depois de bloquear. Quem já assinava os eventos continua ligado.

Ficam de fora, de propósito: o que executa programas (`open_terminal`, `open_browser` e os atalhos próprios), `quit`, `lock` (bloquear é do atalho e do botão dos Ajustes rápidos; um programa pede o bloqueio ao sistema com `loginctl lock-session`), `start_menu` e `switch_layout` (o do teclado), e tudo o que é chave do `koema-comp.toml` (espaço, margem, borda, regras): para mudar um ajuste, um script edita o arquivo, que é relido ao salvar.

### `koemactl`

`koemactl <comando> [argumento]` manda uma linha ao socket de `KOEMA_COMP_SOCKET` e sai. O argumento é uma palavra depois do nome: `koemactl set-tiling on`, `koemactl set-tiling-layout grid`. Os textos dele são em inglês.

- `koemactl subscribe` assina os eventos e imprime cada linha assim que chega, a resposta com o estado inteiro primeiro, sem guardar nada. Fica rodando até ser interrompido (Ctrl+C) ou até o Koema Comp fechar a conexão, quando sai com 0; sai com 1 se a assinatura for recusada. Para um script: `koemactl subscribe | while read -r linha; do …; done`.
- `koemactl workspaces` e `koemactl windows` fazem as consultas de mesmo nome e imprimem a resposta, em JSON, numa linha.
- `--window <número>` vale nos comandos que levam `window`: `koemactl close-window --window 41`, `koemactl focus-window --window 41`.
- `--workspace <número>` vale nos comandos que levam `workspace`: `koemactl set-tiling-layout grid --workspace 3`. No lugar do número cabe o conector do monitor e a posição da Área nele, a partir de 1: `koemactl focus-workspace --workspace DP-1:2`. O `koemactl` pergunta o número ao Koema Comp antes de mandar o comando; o socket só aceita números.

- Com `ok` que não é `null`, imprime o valor, em JSON, na saída; com `null`, não imprime nada. Sai com 0.
- Sai com 1, e a razão na saída de erro, quando o Koema Comp responde `error`, quando `KOEMA_COMP_SOCKET` não existe, quando o socket não abre ou não responde em 5 segundos, e quando a resposta tem outra `version`.
- Sai com 2, sem falar com o socket, para um comando que não conhece, com palavras a mais ou a menos, ou com outra palavra que não `on` ou `off`, com `--window` ou `--workspace` num comando que não o leva, e com um valor que não é número.
- `koemactl`, `koemactl --help` e `koemactl -h` listam os comandos.

A lista de comandos está em `crates/koemactl/src/lib.rs` (`COMMANDS`), e a do Koema Comp em `crates/koema-comp/src/query.rs`; um teste confere que as duas têm os mesmos nomes, e que os comandos que levam `window` e `workspace` são os mesmos nas duas, e que esta página e o manual (`docs/manual.md`) trazem cada um.

## Para quem muda o formato

- Uma consulta nova, ou um campo novo num objeto, não muda a versão. O cliente ignora o que não conhece.
- Tirar ou mudar o sentido de um campo muda `version`.
- Um tipo de evento novo, ou uma chave nova num evento, não muda a versão. O cliente ignora o evento que não conhece.
- Um comando novo, ou um argumento novo e opcional, não muda a versão. Uma consulta ou um comando desconhecido continua sendo erro.
