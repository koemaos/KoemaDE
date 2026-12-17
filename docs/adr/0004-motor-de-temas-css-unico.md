# 0004: Um motor de temas CSS único; a sintaxe do Taskbar Styler não é suportada

Data: 2026-11-23
Status: aceita

## Contexto

O projeto original pedia o porte do Windows 11 Taskbar Styler para a Barra de Tarefas. O styler não implementa uma barra: ele reestiliza a barra do Windows com regras escritas contra a árvore interna de elementos XAML dela, usando propriedades XAML. Os 52 temas embutidos dependem dessa árvore.

A Ilha, por herdar o YASB, já exige um motor de temas CSS.

## Decisão

A Barra de Tarefas é própria do Koema Shell e usa o mesmo motor de temas CSS da Ilha. Os temas do styler que interessarem são convertidos para CSS, um a um. A sintaxe do styler (seletores XAML, regras, expressões) não é implementada.

## Por quê

- Um único sistema de temas para manter e para o usuário aprender.
- Emular a árvore e as propriedades XAML do Windows fora do Windows seria o item mais caro e frágil do projeto.

## Custo aceito

Temas novos da comunidade do styler não carregam direto; cada um precisa de conversão.

## Revisão de 2026-11-25

Confirmada pelo mantenedor depois de o Shell estar em uso. O alcance do motor de Temas:

- Um Tema é um arquivo CSS só. Ele estiliza a Barra de Tarefas, os Painéis, os menus de botão direito, a faixa de erros de configuração e, quando existir, a Ilha.
- O Desfoque é declarado no próprio Tema, por elemento, pelas propriedades de prefixo `-koema-` (força e raio dos cantos), que o Koema Shell lê antes de entregar o CSS ao GTK.
- Os Temas embutidos definem a cor de cada nó que desenham, para o tema GTK do sistema não aparecer por baixo.
- Um Tema não alcança a Moldura das janelas, desenhada pelo Koema Comp: ela segue a escolha entre claro e escuro e os ajustes da configuração. Estendê-la aos Temas fica para uma versão futura.
- Um Tema não alcança o Painel de Configurações, que tem folha de estilo própria com as duas paletas: um Tema malfeito nunca deixa as configurações ilegíveis.
- Um Tema com erro nunca substitui o que está em vigor, e o erro aparece na tela.

## Revisão de 2026-12-13: o Tema é o único controle de claro ou escuro

Decidida pelo mantenedor depois de usar a sessão de verdade: a página Temas e o "Claro ou escuro" da página Aparência eram dois controles parecidos, e escolher o Koema Claro deixava o Painel de Configurações e a Moldura escuros. Um controle só: o Tema escolhido define também o claro ou escuro, e o "Claro ou escuro" saiu da página Aparência. Muda estes pontos da revisão de 2026-11-25:

- Cada Tema diz se é claro ou escuro, pela propriedade `-koema-color-scheme: light` ou `dark`, em qualquer regra; os embutidos a dizem, e um Tema de fora que não diz nada é escuro. A Moldura das janelas, o Painel de Configurações, a Plumagem, a tela de bloqueio e os aplicativos que seguem a preferência do sistema seguem esse valor, e trocar o Tema os troca na hora.
- O CSS do Tema continua sem alcançar a Moldura e o Painel de Configurações: dele só vale o claro ou escuro, e quem os pinta são as paletas do Koema, nas duas versões. Um Tema malfeito continua sem deixar as configurações ilegíveis.
- O Koema Comp não lê o CSS, só procura essa declaração no arquivo do Tema escolhido em `shell.toml`; por isso a propriedade e os nomes dos Temas embutidos estão em `koema-config`, que o Koema Comp, o Koema Shell e o Painel dividem.
- Uma regra só para quem lê o claro ou escuro (Koema Comp, Koema Shell, Painel de Configurações, tela de bloqueio): `koema_config::shell::color_scheme`, que depende só do `shell.toml` e do arquivo escolhido. Um Tema com erro de CSS não entra em vigor (o Shell fica com o desenho do anterior), mas o claro ou escuro dele vale mesmo assim, porque o Koema Comp não tem como saber do erro e os dois nunca devem divergir. O Koema Comp lê também o arquivo de um Tema escolhido por caminho fora de `themes/` quando ele é salvo.
- "Automático" saiu da lista de Temas: sem Tema escolhido vale o Koema Escuro. A chave `color_scheme` de `appearance.toml` de versões antigas é lida sem erro nem aviso e não decide mais nada.
- A tela de entrada continua com o Tema que o administrador escolhe em `/etc/koema/login.toml`.
