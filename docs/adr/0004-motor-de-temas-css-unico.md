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
- Um Tema não alcança a Moldura das janelas, desenhada pelo koemaWM: ela segue a escolha entre claro e escuro e os ajustes da configuração. Estendê-la aos Temas fica para uma versão futura.
- Um Tema não alcança o Painel de Configurações, que tem folha de estilo própria com as duas paletas: um Tema malfeito nunca deixa as configurações ilegíveis.
- Um Tema com erro nunca substitui o que está em vigor, e o erro aparece na tela.
