# 0008: Os arquivos são a fonte da verdade; o Painel de Configurações só os edita

Data: 2026-11-25
Status: aceita

## Contexto

Há o Painel de Configurações e a configuração do Koema Comp e do Koema Shell. O usuário avançado quer editar arquivos de texto; o usuário comum quer um aplicativo. Os dois caminhos precisam conviver sem um apagar o trabalho do outro.

## Decisão

- Toda a configuração fica em arquivos de texto em `~/.config/koema/`, em TOML, e os Temas em CSS. O Painel de Configurações não guarda nada por conta própria.
- Uma biblioteca só, sem GTK e sem Smithay, guarda o modelo: tipos, leitura, validação, padrões e gravação. O Koema Comp, o Koema Shell e o Painel de Configurações a usam.
- O Painel de Configurações muda uma chave por vez, relendo o arquivo antes, e preserva comentários, ordem e chaves desconhecidas. Nunca sobrescreve um arquivo com erro de sintaxe.
- Exceção (aceita pelo mantenedor em 2026-11-27): na página Atalhos, a troca de uma combinação entre duas ações e o "voltar todos ao padrão" gravam todas as chaves envolvidas numa gravação só. Gravadas uma por vez, o arquivo ficaria por um instante com duas ações na mesma combinação, e o Koema Comp, que relê a cada gravação, poderia ler justo esse estado.
- Exceção (aceita pelo mantenedor em 2026-12-04): o que pertence a um serviço do sistema (rede, Bluetooth, brilho, bateria e plano de energia, data e hora, usuários, atualizações) é lido e mudado direto no serviço, e nada disso é copiado para `~/.config/koema/`. Os Ajustes rápidos e as páginas do Painel de Configurações mostram o que o serviço diz naquele momento, então uma mudança feita por outro programa aparece neles. Os arquivos continuam donos só do que é do Koema. Espelhar essas opções em arquivos criaria duas fontes da verdade.
- O arquivo guarda só o que difere do padrão: voltar uma opção ao padrão remove a chave. Um arquivo de exemplo comentado, gerado do modelo, mostra tudo o que existe.
- Um erro nunca derruba a sessão: valor inválido mantém o valor em vigor só daquela chave, arquivo inválido não muda nada, e o erro aparece na tela com arquivo, linha e motivo.
- O Koema Comp e o Koema Shell recarregam ao detectar mudança. As opções de linha de comando ganham do arquivo.

## Por quê

- Um arquivo que guarda só as diferenças deixa um padrão melhorado numa versão futura chegar a quem já usou o Painel de Configurações.
- Uma biblioteca só impede que os três programas discordem sobre o que um arquivo quer dizer.
- A configuração copia, versiona e restaura como qualquer pasta de texto.

## Custo aceito

O arquivo do usuário não mostra, sozinho, todos os valores em vigor; é preciso olhar o exemplo. Preservar o formato exige editar o texto do arquivo, e não regravá-lo a partir do modelo.
